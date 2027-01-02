import { parseObserveTransport } from "gua-value-tools";
import type { GameInputCommandInput, GameInputCompletion } from "./index.js";
import {
  GameTimeError, gameTimeRequest, parseStatus, samePolicy,
  type GameTimeCommand, type GameTimeStatus, type GameTimeTool,
} from "./game-time-contract.js";

export class BridgeRejectionError extends Error {}

// Only rejected preconditions for an individual command preserve a valid lease.
// A bridge that withdraws game_time_v1 can also report "unsupported".
class LocalPreconditionError extends GameTimeError {}

type InputGuard = { expectedSessionEpoch: number; expectedProfile: 0; expectedRevision: number };
export type TimeWireCommand = GameTimeCommand | GameInputCommandInput
  | { type: "get_version" | "get_observe_snapshot" | "get_ui_tree" | "get_game_input_state" | "get_game_input_actions" }
  | { type: "poll_game_input"; requestId: number }
  | ({ type: `guarded_${GameInputCommandInput["type"]}` } & InputGuard)
  | ({ type: "guarded_poll_game_input"; requestId: number } & InputGuard);

interface Transport {
  connect(timeoutMs: number, signal?: AbortSignal): Promise<WebSocket>;
  request(command: TimeWireCommand, timeoutMs: number, signal: AbortSignal | undefined, socket: WebSocket,
    sent?: (socket: WebSocket, id: number) => void): Promise<unknown>;
}

interface Observation {
  socket: WebSocket;
  status: GameTimeStatus;
  capabilities: string[];
}

interface Lease extends Observation {
  handle: number;
  expires: number;
  last: GameTimeStatus;
}

const stale = "Read get_game_time again and acquire a new lease before sending game input or time commands.";
const busy = "Game time or game input is busy. Wait for the current operation or owner to finish.";
const permission = "A development or QA Debug host must explicitly authorize game time. Player cannot elevate its profile.";
const legacy = "This bridge does not support game_time_v1. Use a current native Gua bridge.";
const unbound = "Register a fixed-tick simulation on the development or QA Debug host before controlling it.";
const hints: Record<string, string> = {
  stale_session: stale, permission_denied: permission, busy,
  unsupported: "The host does not support this operation. Check get_game_time for its scope and controls.",
  invalid_state: "Step requires a paused simulation. Speed changes require a running simulation.",
  invalid_request: "Check the requested ticks, scale and lease against get_game_time.",
  host_failed: "The host must recover the failed simulation or input cleanup before a new acquisition.",
};

function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function invalid(message: string): never {
  throw new GameTimeError("invalid_response", message);
}

function rejection(message: string): GameTimeError {
  if (/unsupported command|unknown command|not supported by this bridge/i.test(message))
    return new GameTimeError("legacy_bridge", legacy);
  if (Object.hasOwn(hints, message)) return new GameTimeError(message, hints[message]!);
  return new GameTimeError("rejected", "The bridge rejected the operation. Check input permissions, the action map and current ownership.");
}

export class GameTimeFailure extends Error {
  constructor(readonly diagnostics: Record<string, unknown>) {
    super(String(diagnostics.error));
  }
}

// One wall-clock budget covers connect, preflight, submission, polling and observation.
// Only the mutation changes the submission evidence. Reads never overwrite its ID.
class Exchange {
  readonly deadline: number;
  private expires = Infinity;
  stage: "before_send" | "awaiting_receipt" | "awaiting_completion" | "awaiting_observation" | "cleanup" = "before_send";
  bridgeCommandId?: number;
  mutation?: TimeWireCommand["type"];
  requestId?: number;
  stepId?: number;
  recovery?: GameTimeStatus;
  cleanup?: string;
  restoration?: string;
  constructor(private readonly transport: Transport, timeoutMs: number, readonly signal?: AbortSignal) {
    this.deadline = performance.now() + timeoutMs;
  }

  limitToLease(expires: number) {
    this.expires = expires;
    this.remaining();
  }

  remaining(): number {
    if (this.signal?.aborted) throw new GameTimeError("cancelled", "MCP request was cancelled.");
    const now = performance.now();
    if (now >= this.expires) throw new GameTimeError("expired", stale);
    const ms = Math.min(this.deadline, this.expires) - now;
    if (ms <= 0) throw new GameTimeError("timeout", "The real-time deadline expired.");
    return Math.ceil(ms);
  }

  async request(socket: WebSocket, command: TimeWireCommand, mutation = false): Promise<unknown> {
    const result = await this.transport.request(command, this.remaining(), this.signal, socket, mutation ? (_, id) => {
      this.bridgeCommandId = id;
      this.mutation = command.type;
      this.stage = "awaiting_receipt";
      // Once release is submitted, recovery can outlive the original lease.
      if (command.type === "game_time_release") this.expires = Infinity;
    } : undefined);
    this.remaining();
    return result;
  }

  async status(socket: WebSocket, command: GameTimeCommand = { type: "get_game_time" }) {
    return parseStatus(await this.request(socket, command, command.type !== "get_game_time"));
  }

  async wait() {
    await Bun.sleep(Math.min(10, this.remaining()));
  }

  noteRecovery(original: GameTimeStatus, status: GameTimeStatus) {
    if (!samePolicy(original, status) || original.controlId !== status.controlId ||
        status.controlled || status.lastEnd === "none") return;
    this.recovery = status;
    this.cleanup = status.cleanup;
    this.restoration = status.lastEnd === "takenOver" ? "takenOver" :
      status.restored && status.paused === original.paused && status.scale === original.scale ? "confirmed" : "failed";
  }

  failure(error: unknown): GameTimeFailure {
    const sent = this.bridgeCommandId !== undefined;
    const refused = error instanceof BridgeRejectionError && this.stage === "awaiting_receipt";
    const reason = error instanceof GameTimeError ? error :
      refused && this.mutation === "game_time_acquire" && error.message === "invalid_state" ?
        new GameTimeError("invalid_state", "This input owner cannot acquire game time after an input lease expires. " + stale) :
      error instanceof BridgeRejectionError ? rejection(error.message) :
      this.signal?.aborted ? new GameTimeError("cancelled", "MCP request was cancelled.") :
      performance.now() >= this.expires ? new GameTimeError("expired", stale) :
      performance.now() >= this.deadline || (error instanceof Error && /Timed out/.test(error.message))
        ? new GameTimeError("timeout", "The real-time deadline expired.")
        : new GameTimeError("transport_error", "The original bridge connection could not confirm the operation.");
    const outcome = !sent ? "not_sent" : refused ? "rejected" : "completion_unconfirmed";
    return new GameTimeFailure({
      code: reason.code, error: reason.message + (outcome === "completion_unconfirmed" ? " Do not retry automatically." : ""),
      stage: this.stage, outcome, requestSent: sent, bridgeCommandId: this.bridgeCommandId,
      stepId: this.stepId, requestId: this.requestId, status: reason.status ?? this.recovery,
      inputCleanup: this.cleanup ?? "unconfirmed", timeRestoration: this.restoration ?? "unconfirmed",
    });
  }
}

function checkOwner(lease: Lease, status: GameTimeStatus) {
  if (!samePolicy(status, lease.status) || status.controlId !== lease.status.controlId ||
      !status.owned || !status.controlled || status.faulted)
    throw new GameTimeError("stale_session", `Game time control lost (${status.lastEnd}). ${stale}`, status);
}

function checkState(lease: Lease, status: GameTimeStatus, last = lease.last,
  expected: Pick<GameTimeStatus, "paused" | "scale"> = last) {
  checkOwner(lease, status);
  if (status.paused !== expected.paused || status.scale !== expected.scale || status.stepId !== last.stepId ||
      status.stepState !== last.stepState || status.publishedFrame !== last.publishedFrame ||
      status.requestedTicks !== last.requestedTicks || status.advancedTicks !== last.advancedTicks ||
      status.tick < last.tick || (last.paused && status.tick !== last.tick))
    invalid("Unexpected change to the controlled simulation.");
}

async function uiFrame(exchange: Exchange, lease: Lease): Promise<number> {
  const tree = await exchange.request(lease.socket, { type: "get_ui_tree" });
  if (!record(tree) || tree.sessionEpoch !== lease.status.sessionEpoch || !Number.isSafeInteger(tree.frameSequence) ||
      (tree.frameSequence as number) < 0 || !Array.isArray(tree.nodes))
    invalid("No UI frame for the controlled epoch.");
  return tree.frameSequence as number;
}

async function step(exchange: Exchange, lease: Lease, before: GameTimeStatus,
  command: Extract<GameTimeCommand, { type: "game_time_step" }>) {
  const frame = await uiFrame(exchange, lease);
  const receipt = await exchange.status(lease.socket, command);
  checkOwner(lease, receipt);
  if (receipt.stepState !== "pending" || receipt.stepId <= before.stepId || receipt.requestedTicks !== command.ticks ||
      receipt.advancedTicks !== 0 || !receipt.paused || receipt.scale !== before.scale || receipt.tick !== before.tick)
    invalid("Invalid game time step receipt.");
  exchange.stepId = receipt.stepId;
  exchange.stage = "awaiting_completion";
  let progressed = 0;
  for (;;) {
    const status = await exchange.status(lease.socket);
    checkOwner(lease, status);
    if (status.stepState === "aborted")
      throw new GameTimeError("aborted", "The game step was interrupted.", status);
    if (status.stepId !== receipt.stepId || status.requestedTicks !== command.ticks || !status.paused ||
        status.scale !== receipt.scale || status.advancedTicks < progressed ||
        status.tick !== receipt.tick + status.advancedTicks ||
        status.gameTimeUs !== receipt.gameTimeUs + status.advancedTicks * receipt.tickUs)
      invalid("Progress does not match the accepted game time step.");
    if (status.stepState === "completed") {
      exchange.stage = "awaiting_observation";
      if (status.publishedFrame <= frame || await uiFrame(exchange, lease) < status.publishedFrame)
        invalid("The completed step did not publish a fresh UI frame.");
      // The host can revoke control while the published frame is in transit.
      const observed = await exchange.status(lease.socket);
      checkState(lease, observed, status);
      return observed;
    }
    progressed = status.advancedTicks;
    await exchange.wait();
  }
}

function checkControl(command: GameTimeCommand, status: GameTimeStatus) {
  if ((command.type === "game_time_pause" && !status.canPause) ||
      (command.type === "game_time_resume" && !status.canResume) ||
      (command.type === "game_time_step" && !status.canStep) ||
      ((command.type === "game_time_slow" || command.type === "game_time_normal") && !status.canScale))
    throw new LocalPreconditionError("unsupported", hints.unsupported!);
  if ((command.type === "game_time_step" && command.ticks > status.maxStepTicks) ||
      (command.type === "game_time_slow" && (command.scale < status.minScale || command.scale > status.maxScale)))
    throw new LocalPreconditionError("invalid_request", hints.invalid_request!);
  if ((command.type === "game_time_step" && !status.paused) ||
      ((command.type === "game_time_slow" || command.type === "game_time_normal") && status.paused))
    throw new LocalPreconditionError("invalid_state", hints.invalid_state!);
}

async function hasHeldInput(exchange: Exchange, socket: WebSocket) {
  const state = await exchange.request(socket, { type: "get_game_input_state" });
  if (!record(state) || state.schemaVersion !== 1 || !Array.isArray(state.held)) invalid("Invalid owner input state.");
  return state.held.length !== 0;
}

// Release is itself the host's owner-scoped cleanup request. No second input
// mutation is necessary. Its time restoration and cleanup have different fences.
async function release(exchange: Exchange, lease: Lease) {
  const original = lease.status;
  let state = await exchange.status(lease.socket, { type: "game_time_release", controlId: original.controlId });
  exchange.stage = "cleanup";
  for (;;) {
    if (!samePolicy(state, original) || state.controlId !== original.controlId || state.controlled ||
        state.lastEnd !== "released") invalid("Recovery no longer belongs to this control.");
    exchange.noteRecovery(original, state);
    if (state.cleanup === "failed") throw new GameTimeError("cleanup_failed", hints.host_failed!, state);
    if (state.cleanup === "confirmed") {
      if (lease.capabilities.includes("game_input_lease_v1")) {
        exchange.cleanup = "unconfirmed";
        if (await hasHeldInput(exchange, lease.socket))
          invalid("The host reported cleanup but this owner still has held input.");
        exchange.cleanup = "confirmed";
      }
      if (exchange.restoration !== "confirmed") throw new GameTimeError("restoration_failed", "The host did not restore the original pause and scale.", state);
      return state;
    }
    await exchange.wait();
    state = await exchange.status(lease.socket);
  }
}

async function discover(exchange: Exchange, socket: WebSocket): Promise<Observation> {
  let version;
  try { version = await exchange.request(socket, { type: "get_version" }); }
  catch (error) {
    if (error instanceof BridgeRejectionError && error.message === "unsupported")
      throw new GameTimeError("legacy_bridge", legacy);
    throw error;
  }
  if (!record(version) || !Array.isArray(version.capabilities)) throw new GameTimeError("legacy_bridge", legacy);
  const capabilities = version.capabilities;
  if (!capabilities.every(item => typeof item === "string") || new Set(capabilities).size !== capabilities.length)
    invalid("Invalid bridge capabilities.");
  if ((capabilities.includes("local_playtest_v1") || capabilities.includes("network_playtest_v1")) &&
      capabilities.includes("game_time_v1"))
    throw new GameTimeError("unsupported", "The paired Playtest controller requires a verified Player connection. Use the ordinary development or QA Debug listener for MCP.");
  if (!capabilities.includes("game_time_v1")) {
    // Native Player, unbound Debug and pre-v1 bridges omit the same flag.
    // Only a read can distinguish their refusals. Never accept an unadvertised provider.
    try { await exchange.request(socket, { type: "get_game_time" }); }
    catch (error) {
      if (error instanceof BridgeRejectionError && error.message === "unsupported")
        throw new GameTimeError("not_registered", unbound);
      throw error;
    }
    throw new GameTimeError("unsupported", "The bridge did not advertise game_time_v1.");
  }
  let epoch: number | undefined;
  if (capabilities.includes("observe_v1")) {
    const response = await exchange.request(socket, { type: "get_observe_snapshot" });
    let snapshot;
    try { snapshot = parseObserveTransport(response, "snapshot"); }
    catch { return invalid("Invalid observation profile or epoch."); }
    if (snapshot.document.profile !== "debug") throw new GameTimeError("permission_denied", permission);
    epoch = snapshot.document.sessionEpoch;
  }
  const status = await exchange.status(socket);
  if (epoch !== undefined && status.sessionEpoch !== epoch) throw new GameTimeError("stale_session", stale, status);
  return { status, socket, capabilities };
}

async function inputGuard(exchange: Exchange, lease: Lease, input: GameInputCommandInput): Promise<InputGuard | undefined> {
  if (input.type === "release_all_game_inputs") return undefined;
  const capability = "actionId" in input ? "semantic_game_input_v1" : "code" in input ? "raw_keyboard_input_v1" :
    input.type.startsWith("pointer_") ? "raw_pointer_input_v1" : input.type === "text_input" ? "text_input_v1" : "raw_gamepad_input_v1";
  if (!lease.capabilities.includes(capability))
    throw new LocalPreconditionError("unsupported", `The host did not authorize ${capability}. Game time does not grant input permissions.`);
  if (input.type === "reset_gamepad") return undefined;
  let revision = 0;
  if ("actionId" in input) {
    const map = await exchange.request(lease.socket, { type: "get_game_input_actions" });
    if (!record(map) || map.sessionEpoch !== lease.status.sessionEpoch || !Number.isSafeInteger(map.revision) ||
        (map.revision as number) < 0 || !Array.isArray(map.actions))
      invalid("Invalid action map for the controlled epoch.");
    revision = map.revision as number;
    // A held ID can disappear from the current map. The host still accepts
    // its owner-scoped release with the latest revision, without confirmation.
    if (input.type !== "release_game_input_action") {
      const actions = map.actions.filter(a => record(a) && a.id === input.actionId);
      if (actions.length !== 1 || typeof actions[0].requiresConfirmation !== "boolean")
        throw new LocalPreconditionError("unsupported", "Expected one authorized input action on the current map.");
      if (actions[0].requiresConfirmation && !input.confirmed)
        throw new LocalPreconditionError("confirmation_required", "This game input action requires confirmed=true.");
    }
  }
  if (!lease.capabilities.includes("guarded_dispatch_v1")) return undefined;
  return { expectedSessionEpoch: lease.status.sessionEpoch, expectedRevision: revision, expectedProfile: 0 };
}

async function applyInput(exchange: Exchange, lease: Lease, input: GameInputCommandInput): Promise<GameInputCompletion> {
  const guard = await inputGuard(exchange, lease, input);
  const wire = { ...input };
  if ("secretKey" in wire) delete wire.secretKey;
  const command: TimeWireCommand = guard
    ? { ...wire, ...guard, type: `guarded_${input.type}` as const } : wire;
  const receipt = await exchange.request(lease.socket, command, true);
  if (!record(receipt) || !Number.isSafeInteger(receipt.requestId) || (receipt.requestId as number) <= 0)
    invalid("Invalid game input receipt.");
  const requestId = exchange.requestId = receipt.requestId as number;
  exchange.stage = "awaiting_completion";
  for (;;) {
    const result = await exchange.request(lease.socket, guard ?
      { type: "guarded_poll_game_input", requestId, ...guard } : { type: "poll_game_input", requestId });
    if (!record(result) || typeof result.completed !== "boolean" ||
        (guard && result.sessionEpoch !== lease.status.sessionEpoch) ||
        ("requestId" in result && result.requestId !== requestId)) invalid("Invalid input poll response.");
    if (result.completed) {
      if (result.requestId !== requestId || typeof result.succeeded !== "boolean" || !Number.isSafeInteger(result.errorCode) ||
          result.succeeded !== (result.errorCode === 0)) invalid("Invalid game input completion.");
      checkState(lease, await exchange.status(lease.socket));
      return { completed: true, requestId, succeeded: result.succeeded, errorCode: result.errorCode as number };
    }
    await exchange.wait();
  }
}

// There is one owner per native WebSocket. Never queue an operation behind a
// release or acquisition where it might accidentally inherit a different owner.
export class GameTimeSession {
  private observation?: Observation;
  private lease?: Lease;
  private lastHandle = 0;
  private loss?: GameTimeFailure;
  private active?: { finished: Promise<void>; abort: AbortController };
  private ordinaryInputs = 0;
  constructor(private readonly transport: Transport) {}

  get ownerSocket() { return this.lease?.socket; }

  async ordinaryInput<T>(work: () => Promise<T>): Promise<T> {
    if (this.loss) throw new GameTimeError("stale_session", stale);
    if (this.active || this.lease) throw new GameTimeError("busy", busy);
    this.ordinaryInputs++;
    try { return await work(); }
    finally { this.ordinaryInputs--; }
  }

  async input(input: GameInputCommandInput, timeoutMs: number, signal: AbortSignal | undefined,
    ordinary: () => Promise<GameInputCompletion>) {
    const lease = this.lease;
    if (!lease) return this.ordinaryInput(ordinary);
    return this.run(timeoutMs, signal, async exchange => {
      await this.current(exchange, lease);
      return applyInput(exchange, lease, input);
    });
  }

  async call(name: GameTimeTool, args: unknown, signal?: AbortSignal): Promise<GameTimeStatus> {
    const { command, timeoutMs } = gameTimeRequest(name, args);
    return this.run(timeoutMs, signal, async exchange => {
      if (command.type === "get_game_time") {
        this.observation = undefined;
        let observed = await this.observe(exchange);
        const lease = this.lease;
        if (lease) {
          if (observed.socket === lease.socket && observed.status.owned) checkState(lease, observed.status);
          else {
            const retired = observed.socket === lease.socket;
            if (retired) exchange.noteRecovery(lease.status, observed.status);
            this.abandon(exchange.failure(new GameTimeError("stale_session", stale)));
            // An expired input owner cannot acquire again. Establish the
            // observation on the live connection the next acquire will use.
            if (retired) observed = await this.observe(exchange);
          }
        }
        this.observation = observed;
        return this.forClient(observed.status, this.lease);
      }
      if (command.type === "game_time_acquire") {
        const status = await this.acquire(exchange, command);
        return this.forClient(status, this.lease);
      }
      const lease = this.lease;
      if (!lease || command.controlId !== lease.handle) throw new LocalPreconditionError("stale_session", stale);
      command.controlId = lease.status.controlId;
      const before = await this.current(exchange, lease);
      checkControl(command, before);
      if (command.type === "game_time_release") {
        const restored = await release(exchange, lease);
        this.lease = undefined;
        this.observation = undefined;
        return this.forClient(restored, lease);
      }
      if (command.type === "game_time_step") {
        lease.last = await step(exchange, lease, before, command);
      } else {
        const state = await exchange.status(lease.socket, command);
        const scale = command.type === "game_time_slow" ? command.scale : command.type === "game_time_normal" ? 1 : before.scale;
        checkState(lease, state, before, { paused: command.type === "game_time_pause", scale });
        lease.last = state;
      }
      return this.forClient(lease.last, lease);
    });
  }

  // Control IDs can restart at 1 in another process, even at the same epoch.
  // Keep the native identity on the wire and never reuse a handle in this MCP.
  private forClient(state: GameTimeStatus, lease?: Lease) {
    return lease && state.controlId === lease.status.controlId && state.sessionEpoch === lease.status.sessionEpoch
      ? { ...state, controlId: lease.handle } : state;
  }

  private async observe(exchange: Exchange) {
    const socket = await this.transport.connect(exchange.remaining(), exchange.signal);
    return discover(exchange, socket);
  }

  private async acquire(exchange: Exchange, command: Extract<GameTimeCommand, { type: "game_time_acquire" }>) {
    if (this.lease) throw new LocalPreconditionError("busy", busy);
    const seen = this.observation;
    if (!seen || seen.status.sessionEpoch !== command.expectedSessionEpoch || seen.socket.readyState !== WebSocket.OPEN)
      throw new GameTimeError("stale_session", stale);
    const current = await discover(exchange, seen.socket);
    const before = current.status;
    if (!samePolicy(seen.status, before)) throw new GameTimeError("stale_session", stale, before);
    if (before.faulted || before.cleanup === "failed") throw new GameTimeError("host_failed", hints.host_failed!, before);
    if (before.controlled || before.cleanup === "pending") throw new GameTimeError("busy", busy, before);
    if (command.leaseMs > before.maxLeaseMs) throw new GameTimeError("invalid_request", hints.invalid_request!);
    if (current.capabilities.includes("game_input_lease_v1") && await hasHeldInput(exchange, seen.socket))
      throw new GameTimeError("busy", "Release this connection's held inputs first.");
    const expires = performance.now() + command.leaseMs;
    exchange.limitToLease(expires);
    const status = await exchange.status(seen.socket, command);
    if (!samePolicy(before, status) || !status.owned || status.controlId <= before.controlId ||
        status.stepState !== "idle" || status.tick < before.tick)
      invalid("Game time acquisition was not confirmed.");
    const handle = Math.max(this.lastHandle + 1, status.controlId);
    if (!Number.isSafeInteger(handle)) invalid("MCP game time handle range exhausted.");
    this.lastHandle = handle;
    this.lease = { ...current, handle, status, expires, last: status };
    this.loss = undefined;
    return status;
  }

  private async current(exchange: Exchange, lease: Lease) {
    const status = await exchange.status(lease.socket);
    checkState(lease, status);
    exchange.limitToLease(lease.expires);
    return status;
  }

  private abandon(failure: GameTimeFailure) {
    const socket = this.lease?.socket ?? this.observation?.socket;
    this.lease = this.observation = undefined;
    this.loss = failure;
    socket?.close();
  }

  private async run<T>(timeoutMs: number, signal: AbortSignal | undefined, work: (exchange: Exchange) => Promise<T>) {
    if (this.active || this.ordinaryInputs) throw new GameTimeError("busy", busy);
    const abort = new AbortController();
    let finish!: () => void;
    this.active = { abort, finished: new Promise<void>(resolve => { finish = resolve; }) };
    const exchange = new Exchange(this.transport, timeoutMs, signal ? AbortSignal.any([abort.signal, signal]) : abort.signal);
    try { return await work(exchange); }
    catch (error) {
      if (this.lease && error instanceof GameTimeError && error.status)
        exchange.noteRecovery(this.lease.status, error.status);
      const failure = exchange.failure(error);
      if (error instanceof GameTimeError && error.status)
        failure.diagnostics.status = this.forClient(error.status, this.lease);
      else if (exchange.recovery) failure.diagnostics.status = this.forClient(exchange.recovery, this.lease);
      const rejected = error instanceof BridgeRejectionError && exchange.stage === "awaiting_receipt";
      const local = !exchange.mutation && error instanceof LocalPreconditionError;
      if ((!local && !rejected && (this.lease || exchange.bridgeCommandId !== undefined)) ||
          (this.lease && rejected && ["stale_session", "permission_denied", "host_failed"].includes(error.message)) ||
          (rejected && exchange.mutation === "game_time_acquire" && error.message === "invalid_state")) {
        this.abandon(failure);
      }
      throw failure;
    } finally { this.active = undefined; finish(); }
  }

  async shutdown() {
    // EOF can arrive just after a final call. Give that call a short grace
    // period, then relinquish an uncertain owner instead of replaying anything.
    const active = this.active;
    if (active) {
      const timer = setTimeout(() => active.abort.abort(), 500);
      try { await active.finished; } finally { clearTimeout(timer); }
    }
    if (this.loss) throw this.loss;
    if (!this.lease) return;
    return this.call("game_time_release", { controlId: this.lease.handle, timeoutMs: 2000 });
  }
}
