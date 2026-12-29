import type { GuaBridgeCallOptions } from "../../packages/webmcp/src/index.js";

export function failure(code: string, message: string) {
  return Object.assign(new Error(message), { code });
}

type Pending<T> = {
  deadline: number;
  resolve(value: T): void;
  reject(reason: Error): void;
  timeout(): void;
};

// Only callbacks/deadlines live in JS. The pending operation, validation,
// correlation and its result belong to Core/Runtime.
export class Requests<T extends { requestId: number }> {
  private readonly pending = new Map<number, Pending<T>>();

  constructor(private readonly cancel: (id: number) => void) {}

  has(id: number) { return this.pending.has(id); }

  async send(enqueue: () => number, { signal, timeoutMs = 5000 }: GuaBridgeCallOptions = {}): Promise<T> {
    if (!Number.isInteger(timeoutMs) || timeoutMs < 0 || timeoutMs > 2147483647) {
      throw failure("invalid_request", "Invalid host timeout.");
    }
    if (signal?.aborted) throw failure("aborted", "Request cancelled.");
    if (!timeoutMs) throw failure("timeout", "No time to apply request.");
    const id = enqueue();
    if (!Number.isSafeInteger(id) || id < 1) throw failure("invalid_request", "Host rejected request (" + id + ").");
    return new Promise<T>((resolve, reject) => {
      const finish = () => {
        this.pending.delete(id);
        signal?.removeEventListener("abort", abort);
        clearTimeout(timer);
      };
      const cancel = (code: string) => {
        finish();
        reject(failure(code, "Host request ended before completion."));
        this.cancel(id);
      };
      const abort = () => cancel("aborted");
      const timeout = () => cancel("timeout");
      const timer = setTimeout(timeout, timeoutMs);
      this.pending.set(id, {
        deadline: performance.now() + timeoutMs,
        resolve: value => { finish(); resolve(value); },
        reject: reason => { finish(); reject(reason); },
        timeout,
      });
      signal?.addEventListener("abort", abort, { once: true });
    });
  }

  expire() {
    // A suspended tab or a slow synchronous host callback delays JS timers.
    const now = performance.now();
    for (const entry of this.pending.values()) if (now >= entry.deadline) entry.timeout();
  }

  collect(poll: (id: number) => T | null) {
    for (const [id, entry] of this.pending) {
      const result = poll(id);
      if (!result) continue;
      if (performance.now() >= entry.deadline) entry.timeout();
      else if (result.requestId !== id) entry.reject(failure("invalid_request", "Host completion ID mismatch."));
      else entry.resolve(result);
    }
  }

  abortAll(cancelIndividually = true) {
    for (const [id, entry] of this.pending) {
      const expired = performance.now() >= entry.deadline;
      entry.reject(failure(expired ? "timeout" : "aborted", "Host session ended."));
      if (cancelIndividually) this.cancel(id);
    }
  }
}
