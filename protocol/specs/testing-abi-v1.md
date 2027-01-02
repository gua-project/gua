# Gua Testing ABI v1

This contract covers the desktop test library `gua_testing` and the declarations
in `<gua/testing.h>`. The runtime protocol, its permissions and the Core C ABI
remain independent. A test process may use an existing local Core context or
connect to a running development host. Installing the SDK grants no host rights.

## Using the desktop SDK

Extract the matching `gua-testing-<rid>-v<version>.zip` into a private prefix.
Use a C++20 compiler and a matching architecture and runtime. Provide the prefix
to CMake with `-DCMAKE_PREFIX_PATH=<prefix>`. A consumer CMakeLists.txt can use

```cmake
cmake_minimum_required(VERSION 3.20)
project(Example LANGUAGES CXX)
find_package(GuaTesting CONFIG REQUIRED)
add_executable(example main.cpp)
target_link_libraries(example PRIVATE gua::testing)
```

The package includes the matching shared Core and exports it as `gua::core`.
Keep both libraries together in `bin` (Windows) or `lib` (Linux and macOS).
Put the Windows bin directory on the test process PATH or copy both DLLs next to
the executable. For relocated Unix executables configure the loader search path.
A minimal main.cpp for a host already listening on IPv4 loopback is

```cpp
#include <gua/testing_client.hpp>
int main() {
    auto client = gua::testing::Client::loopback(17890);
    auto start = client.by_id("start");
    auto result = start.click();
    result.require_success();
    client.by_id("ready").resolve().require_success();
}
```

Use `Client::local(context)` for a borrowed local context. The host must keep
pumping requests on its own thread during synchronous actions. Keep the client
alive for all its locators. The existing eager query helpers in `<gua/testing.hpp>`
retain their original queue-only semantics. Use `<gua/testing_artifacts.hpp>`
and `<gua/testing_trace.hpp>` for files and comparisons.

In .NET reference `Gua.Testing` and the required `Gua.Testing.Snapshots`,
`Gua.Testing.Visual` or `Gua.Testing.Recording` packages of the same version.
The standard desktop packages select native assets by RID. Source builds on
.NET 10 can point `GUA_NATIVE_DIR` at Core and `GUA_TESTING_NATIVE_DIR` at
Testing. Set `GUA_RUNTIME_NATIVE_DIR` separately for runtime hosts. Platforms
loading netstandard2.1 assemblies must provide the matching native libraries to
the host loader.

## Compatibility and ownership

* Use C linkage, cdecl, fixed-width status and ID types and native `size_t`
  for byte lengths. Check `gua_testing_abi_version() == 1` before creating
  handles. A different major is unsupported. Incompatible signatures or JSON
  meanings require new entry points. Ignore additional output properties.
  `gua_testing_copy_build_info_json` reports this binary's compiled identity.
  It returns the required capacity including NUL and writes at most capacity
  bytes when the pointer and capacity permit. Supply the matching Core build.
* Text inputs are UTF-8, terminated by a single NUL, borrowed during the call.
  Use JSON objects with unique keys, finite JSON numbers and no trailing data.
  Pass `{}` for default options. IDs are exact unsigned 64-bit integers.
  RGBA and PNG spans are borrowed for the call. No allocator or exception
  crosses the boundary.
* A non-null result is owned by its caller. Its UTF-8 JSON, optional bytes and
  other fields are immutable until exactly one `gua_testing_result_destroy`.
  Later operations and destruction of the originating client or context do not
  invalidate them. The bytes accessor takes a non-null size output, returning
  null and length zero when absent. Copy borrowed data before destroying the
  result. Never run the original command again to size a buffer.
* Null result means allocation failure. A null client, token or trace means
  creation failed. Destruction accepts null. Never use a destroyed handle.
  Call the matching destroy function from the same library. Serialize access
  per client and trace. A local client borrows a live Core context until client
  destruction. Client destruction closes its owned connection.
* An optional one-shot cancellation token may be shared. Only
  `gua_testing_cancel_request` may race with an active operation. Request
  cancellation, wait for every call using the token to return, then destroy
  clients, trace writers, tokens and finally any borrowed contexts. Cancellation
  cannot roll back a dispatched action. Preserve the primary outcome separately
  from cleanup and storage outcomes.
* Status 0 means successful execution. Positive 1 is a pending resolution.
  Negative codes in `testing.h` distinguish invalid data, unsupported operation
  or version, ambiguity, host rejection, confirmed failure, timeout,
  cancellation, unconfirmed outcome, disconnect, storage failure, internal
  failure and invalid snapshot rule. Comparisons also require `matched == 1`
  to pass. A mismatch is 0 and a non-comparison is -1.

## Client and host completion

`gua_testing_local_v1` borrows a non-null context. A remote-enabled development
build also provides `gua_testing_loopback_v1(port)` for a nonzero TCP port.
It opens a single WebSocket to 127.0.0.1 on first use. A local-only build
returns null for loopback. Use a new client after connection loss. Existing
managed transports keep their own connection and authentication policies.

For a binding with its own TCP/TLS stack, `gua_testing_stream_v1(&stream)`
creates two independently owned handles on remote-enabled builds only.
One I/O thread serves the stream, while the serialized client calls
`gua_testing_authenticate_v1` with the HTTP authority and a separate
64-character lowercase hex key before using the normal client APIs.
The binding must connect directly to that endpoint and verify the certificate
chain and server identity for WSS. Plain WS is for trusted isolated networks.
The client drives a single WebSocket upgrade, sends the key as its first text
message and requires the sole field `type: authenticated` in a text response
of at most 256 bytes. Never follow redirects, reconnect or downgrade.

On a [Network Playtest](game-time-v1.md#network_playtest_v1) stream, read
`get_version` before Observe. The Testing client requires `network_playtest_v1`
and `observe_v1`, checks the role against the time capability, and pins the
device and instance across snapshots, subscriptions and polls. Ordinary
connections reject the extra binding. A Trace interval checks continuity of
that binding in memory and omits it from the recorded observation.

`gua_testing_stream_take_v1` blocks until a positive byte count to write
(copied into the caller buffer), a negative count indicating the maximum
bytes to read, or zero for closed. Complete each nonzero transfer once with
`gua_testing_stream_complete_v1`, the buffer and a positive actual count
within that bound, or zero on EOF/error. No pointers are retained after
either call. Destroying either endpoint wakes the other endpoint's ABI wait.
The binding must interrupt blocking socket I/O when the client is closed
(`gua_testing_stream_closed_v1`) or destroyed, and join its pump. Each
handle must outlive its own calls. No callback crosses the ABI.

`gua_testing_execute_v1` takes a command object as defined by the SDK's
`schema/testing-command-v1.schema.json`. The monotonic `timeoutMs`
(default 1000, nonnegative) covers resolution, dispatch and completion as one
budget. The positive `pollMs` defaults to 10. A zero budget expires immediately.
The following operations use `op` to select the command.

| op | Required fields | Successful output |
| --- | --- | --- |
| tree, tree_v3, world, diagnostics, screenshot | none | corresponding host JSON |
| query | selector | zero or more matching nodes in `nodes`, with the observed frame metadata |
| resolve | selector | one matching node ID, plus the matching `nodes` array in SDKs with query support |
| hidden | selector | absent or hidden |
| actionable | selector, action | one visible, enabled node publishing the action |
| act | selector, action, action-specific arguments | correlated successful completion |
| game_input | operation, arguments, allowGameInput, explicit allowRawInput for Raw | correlated input completion owned by this connection |
| release_inputs | none | correlated completion of this connection's release-all |

Use a protocol selector object. Optional `filter` fields are boolean `focused`,
`selected`, `checked`, `expanded`, `modal`, a published action name `byAction`, string `value`
and boolean `contains`. Hidden waits take no filter. For example,
`{"op":"act","selector":{"id":{"value":"start"}},"action":"click","timeoutMs":3000}`.
Actions use protocol names `click`, `focus`, `set_value`, `set_checked`,
`select`, `scroll`, `press_key`, `expand` and `collapse`. The last two
take no arguments. `tree_v3` and the [composite UI](composite-ui.md)
filters and operations require the corresponding host features. Omitting
the value of `select` requests self-selection on a tree item.
Set `arguments` to the matching object
with `value`, `checked`, `deltaX` and `deltaY` with optional `scrollUnit`,
or `key` with optional `modifiers`. Mark sensitive input explicitly. Only
`press_key` may target `currentFocus:true` with the selector omitted.

The C++ client keeps the ordinary role locator syntax. Each action returns
a `Result` with a correlated completion or a specific failure.

```cpp
auto folder = client.by_role("treeitem", "Folder");
auto expanded = folder.expand();
if (!expanded.ok()) return expanded;
auto selected = client.by_role("treeitem", "Save 7").select();
if (!selected.ok()) return selected;
return folder.where_expanded().collapse();
```

`gua_testing_resolve_v1` consumes a before tree, query response and after
tree plus the filters above and an optional numeric Core `action`. The trees
must agree on session epoch, revision and nodes. A changed frame with identical
semantics is acceptable. An unstable read is pending. IDs must be unique.
Return `stable` and `ids`, and on a stable read include `visible`, `enabled`
and `actionPublished`. Multiple matches are ambiguous. The client resolves
again immediately before dispatch. The additive `query` operation uses the same
stability and filter decisions, accepts multiple matches, and returns the nodes
from the same verified frame. A stable empty array is not a successful strict
resolution. Older SDKs without this operation reject the command.

`gua_testing_ui_begin_v1` accepts the same `act` document and returns
after enqueue. Status 0 here means acceptance only. The returned opaque
receipt borrows its client until `gua_testing_ui_receipt_destroy`. It
retains the specific request, guard and original session, without retaining
the cancellation token or a sensitive value. Serialize calls on the client
and all its receipts. `gua_testing_ui_poll_v1` takes a fresh `timeoutMs`,
`pollMs` budget and cancellation token per call. Pass 0 to poll once or
1 to wait for completion. Only a successful `pending:true` poll can be
repeated. An acceptance or pending result has `hostConfirmed:false` and
cannot be recorded as a completed action. The final response follows the
same correlation, redaction and recording rules as synchronous execution.
Destroying a receipt discards local state without consuming a result or
cancelling an already accepted action.

`gua_testing_input_begin_v1` applies the same opt-ins, confirmation and guard
as live `game_input`. It returns an exclusive receipt at `input-enqueue`.
Use `gua_testing_input_poll_v1` with the same one-poll or bounded-wait flag
as UI. The stage is `input-completion` and a pending receipt always has
`pending:true` and `hostConfirmed:false`. Keep the client alive and reserved
until `gua_testing_input_receipt_destroy`. Abandoning a pending receipt
disconnects the owner to trigger host cleanup. Disconnection does not
confirm release. After a successful hold, explicitly call `release_inputs`
on that connection and check the cleanup completion.

`gua_testing_next_event_v1` explicitly consumes the next event, including
observed host events with request ID zero, or returns JSON null when empty.
It takes the same budget and returns an event with a masked sensitive value.
A queue reader needs exclusive access. Do not drain a queue while other
clients or receipts are waiting for completions from it.

The additive remote-only `game_input` operation uses the same verb names,
argument shapes, completion and receipt checks as mixed Replay. Provide live
arguments, including the actual authorized value and any boolean `sensitive`
or `confirmed` flags, separately from stored recordings. The Testing client
requires `allowGameInput:true` and also `allowRawInput:true` for physical
keys, pointer, gamepad or text. Guarded calls support only the player verbs
in [guarded dispatch](guarded-dispatch-v1.md). Unguarded sessions also
support `reset_gamepad` with a gamepad index. Diagnostic results
omit the arguments. A live hold survives a successful call. Use
`release_inputs` to obtain confirmed cleanup. A lost connection requests
host cleanup but cannot confirm it. Use a dedicated client per input owner.
The host must continue to drain cleanup and advance leases in unscaled time.

Remote `act` and `game_input` optionally accept a `guard` object with the
observed `sourceId`, `sessionEpoch`, `profile` (0 Debug or 1 Player) and
`revision` from the UI tree or semantic Action Map. With this option the
client checks the capability and Observe identity on the pinned connection,
then uses the guarded wire verbs and the original guard for every poll.
Never downgrade to an unguarded operation. The host checks the authoritative
profile and epoch and, where applicable, the revision. An uncertain guarded
dispatch closes the connection. Guarded key modifiers use the full unsigned
32-bit wire range. Recording v1 and ordinary act keep their 0–15 limit.

The additive `gua_testing_bridge_v1` accepts an existing bridge command object
on a remote client. Omit the transport ID and profile. Pass `timeoutMs` and
`pollMs` separately in options. It uses the same connection, cancellation and
budget as the client and retains no second copy of host state. It supports
version, logs, context status/reset, on-demand screenshot, World query,
semantic lint, Observe, Spatial, clock and input map/search/state commands
from the [protocol](protocol.md). Other commands, including ordinary input
and UI dispatch, are unsupported. The host still owns every permission.
Results follow the wire command, including pending and unavailable responses.
For `clock_run_for`, wait for the acknowledged operation sequence and a
published frame past the receipt's boundary in the same epoch. A failed
control call cannot prove absence of side effects. Never retry automatically.

A successful enqueue is a receipt only. Never retry after dispatch. Poll the
same host session for that nonzero request ID. Any epoch in a receipt or
completion must match the observed host session, even for an unguarded
operation whose wire format permits omitting the epoch. Within a client connection,
require increasing receipts separately for UI and game input (including
cleanup). Treat repeated or decreasing IDs as unconfirmed before polling.
`gua_testing_completion_v1` checks ID, action, target (null only for
current-focus key presses), known epoch
and success/error consistency. Epoch zero in this helper denotes an unknown
legacy epoch. Only a matching successful result with error zero confirms
success. A matching negative completion means failure. A mismatched response
is unconfirmed. Preserve the receipt, stage, host confirmation and any unknown
side effects in diagnostics even when timeout, cancellation, reset or
connection loss interrupts polling. Check the target state independently after
success. A late completion cannot retroactively change a returned result.

## Semantic baselines

`gua_testing_snapshot_v1` takes the UI tree and an optional World tree.
Provide a string `screen` with a `nodes` array and, for World, a string `scene`
with an `objects` array. Each collection requires nonempty unique string IDs.
Supply a snapshot version 1 document or a null baseline pointer. Only the
caller may approve or write a baseline.

* Canonical output has `snapshotVersion: 1`, `ui` and optionally `world`.
  Sort object keys in ordinal UTF-16 order. Preserve array order and exact
  decimal values, including integers above 2^53. By default remove
  `sessionEpoch`, `frameSequence` and `revision` from each tree and remove
  `position` and `bounds` from the collection items. Set boolean options
  `includeRuntimeMetadata` or `includeGeometry` to retain them.
* Each entry of the optional `rules` array has a `path` from the document root,
  an `action` of `mask` or `ignore` and optionally an `itemId` string.
  Use JSON Pointer escaping for properties and `*` to match any segment.
  An array index must be a wildcard. For example,
  `{"rules":[{"path":"/ui/nodes/*/value","itemId":"email","action":"mask"}]}`.
  Rules apply to both documents before comparison and artifact generation.
  Ignore removes a value and takes precedence over replacing it with
  `"[MASKED]"`. Keep the version and item IDs intact for later comparisons.
* JSON results include normalized `actual`, `expected` (null if missing),
  `matched`, `reason` and `differences`. The reason is `baseline_missing`,
  `semantic_difference` or `matched`. Each difference has a `kind` of
  `added`, `removed`, `changed` or `order`, a `path` and nullable JSON text
  in `expectedJson` and `actualJson`. Collection items use `@<escaped-id>`
  segments. Compare relative order among common IDs separately from membership.
  Result bytes hold the normalized actual UTF-8 document with one final LF.

## Visual baselines

`gua_testing_compare_rgba_v1` takes tightly packed RGBA8 images, top row
first, exactly width × height × 4 bytes each. A missing baseline uses a null
pointer and zero length and dimensions. `gua_testing_compare_png_v1` accepts
encoded PNGs and returns an encoded PNG diff. Desktop distribution builds
enable `GUA_TESTING_PNG`. A build without the codec returns `UNSUPPORTED`
for this entry point. The decoder accepts at most 67,108,864 pixels per image.
The .NET file API retains its PNG codec and passes decoded spans to RGBA.

Both comparisons take `pixelThreshold` and `maxDifferentPixelRatio` in [0, 1],
defaulting to zero. Count a pixel once if any absolute channel delta divided
by 255 in single precision strictly exceeds the threshold, including alpha.
Each optional `masks` rectangle has signed 32-bit `x`, `y`, `width` and
`height` with nonnegative extents. Exclude the union of half-open rectangles
from both counts. The ratio is zero if all pixels are masked. Pass when the
double precision ratio is at most the configured maximum.

Read `width`, `height`, `expectedWidth`, `expectedHeight`, `comparedPixels`,
`differentPixels`, `differentPixelRatio`, `matched` and `reason` from the
JSON result. Both `matched` and `pixel_difference` provide diff bytes with
absolute RGB deltas and opaque alpha. Masked pixels are black. A
`baseline_missing` or `dimension_mismatch` result always fails comparison
and has no diff bytes. Invalid buffers fail the operation itself.

Observe replies on this path must follow [Observe transport](observe-transport-v1.md).
Malformed success replies, including invalid subscription IDs, empty names,
mismatched catalog counts or skipped changes, are unconfirmed and close the
connection. Track source, profile, epoch and sequence per subscription. An
`ok` poll must return every sequence after the cursor through the reported
sequence. After a gap or stale session, resubscribe before accepting changes.
An explicit rejection of a poll keeps the existing cursor. Disposing a token
with an unconfirmed unsubscribe closes its owning connection.

## Trace

`gua_testing_redact_v1` takes JSON and an optional array of secret strings.
Apply known secrets to property names and string values. At each position
in the original text, take the longest match. Redact the union of overlapping
matches once. Never scan the replacement text for additional matches.
Skip empty or null secrets. Fail on conflicting redacted keys. An object
marked with boolean `sensitive` or `mask` equal to true becomes
`{"redacted":true}`. A sensitive argument of 1 replaces the whole payload
with `"[redacted]"`. Redaction precedes retention, hashing and file I/O.
Use public labels, IDs and metadata and explicitly mark private content.

Pass a parent directory and a writable trace pointer to
`gua_testing_trace_create_v1`. The new handle and generated `traceId`
are available on success. Files follow Trace v1 under that ID, with
`manifest.json`, newline-delimited `events.jsonl` and SHA-256-addressed JSON
in `snapshots` and `attachments`. The caller controls access to the parent
directory and supplies authorized observations. The profile label alone
cannot obtain, restrict or convert host data.

| Creation option | Default | Other choices or limits |
| --- | --- | --- |
| captureMode | recent | streaming |
| savePolicy | onFailure | always |
| profile | debug | player |
| secrets | [] | array as for redaction |
| maxSteps | 100 | 1–10,000 retained correlation entries by step |
| maxMemoryBytes | 16 MiB | at least 1,024 |
| maxArtifactBytes | 256 MiB | at least 1,024 |
| maxAttachmentBytes | 4 MiB | positive, also applies to snapshots |
| maxEventBytes | 256 KiB | at least 256 for event data |
| maxQueueItems | 256 | 1–65,536 |
| flushTimeoutMs | 5,000 | positive |

Send one JSON command per `gua_testing_trace_write_v1`. New trace, step and
observation IDs are also available as UTF-8 result bytes without a terminator.
A request key is an object with a public `sourceId` and canonical unsigned
decimal strings for `sessionEpoch` and `requestId`. Use the four outcomes
`passed`, `failed`, `unknown` and `interrupted`.

| op | Input and effect |
| --- | --- |
| begin | Supply `kind` (action, assertion, mark or lifecycle), `label`, optional `parentStepId` and `request`. An already retained key returns the existing `stepId`. |
| end | Supply `stepId` and `outcome` once. |
| correlate | Associate a `stepId` and a `request`. Reject conflicting associations. |
| action | Supply `stepId`, `sourceId`, numeric `status` and the act JSON `result`. Record the receipt if present and the confirmed host result or caller outcome. |
| phase | Supply a retained `request`, `phase` and `result`. Late facts may follow step end. |
| lifecycle | Collect a bounded Debug diagnostics journal at the caller's polling boundary. |
| record | Supply `stepId`, an event `type` and JSON `data`. |
| observe | Supply `stepId`, `channel`, `reason`, `availability`, `host` and optional `content` and `continuity` (default unverified). Host identifies `sourceId` and decimal string `sessionEpoch` with optional decimal string `frame` and `revision`. Returns `observationId`. |
| observeInterval | Supply an authorized Observe transport envelope at a collection boundary, as described below. |
| attach | Supply `stepId`, a `schema` identifier and JSON `content`. |
| captureFailure | Record failure to capture authorized data with `stepId`, `channel` and `reason`. This keeps an otherwise passing onFailure trace. |
| primary | Fix the caller's `outcome` once. |
| flush | Request a bounded checkpoint. |
| complete | Finalize using `outcome` unless primary was set. |
| status | Inspect the manifest including outcome, sequence and quality, also after completion. |

For `lifecycle`, pass the authorized [native lifecycle journal](../schema/trace-lifecycle.schema.json)
as `journal`. The initial call establishes a baseline and omits earlier
facts. Supply the returned `sourceId` and decimal `lastSequence` (as `after`)
on the next call. The reply includes `accepted`, the number of new phases
recorded. Sequences are deduplicated per trace and source, up to 64
sources. A changed source, missing history or uncorrelated late phase is
reported in the quality issues. Use a null journal for a host without the
extension, and `failed: true` for an acquisition error. Player traces reject
this operation. Do not request Debug diagnostics on their behalf.

The request source is `native:<sourceId>:ui:0` or
`native:<sourceId>:input:<ownerId>`. Bind a caller step before capture
using `action` or `correlate` with the observed request ID and epoch.
Unknown requests can start lifecycle steps only at enqueue,
release-requested or owner-disconnected. Host facts never consume a
completion or change a caller's result. A host completion after an
unknown/interrupted caller outcome without a confirmed result is stored
as `late-completion`. Keep polling through the desired cleanup boundary
before completing the trace.

`observeInterval` implements the [Trace v1 Observe rules](trace-v1.md).
The caller owns the subscription. `kind: "start"` accepts a `stepId`,
nonempty `reason` and the subscription snapshot in `data`. A successful
start reserves one of 64 live intervals. Pass its `intervalId` with
`kind: "poll"` and the entire changes envelope, or `kind: "snapshot"` and
a new independent snapshot. A null `data` records a failed acquisition.
These commands report `availability`, `intervalId` and the number of stored
`changes`. Only `available` indicates a successful capture. A storage
failure is a separate ABI error. Poll continuity is checked for the whole
batch before storing any change. After a gap, stale session or failed poll,
repeat the missing reason without reading the host until a new subscription
starts. A read cannot repair missing history. `kind: "release"` accepts
only `op`, `kind` and `intervalId`, and releases the collector state.

`captureFailure` accepts only the channels `attachment`, `screenshot`, `tree`,
`diagnostics`, `gua.spatial.batch.r1` and the fixed reasons `attachment-failed`,
`attachment-unavailable`, `attachment-invalid`, `profile-mismatch`,
`screenshot-unavailable`, `spatial-storage-omitted`, `diagnostics-failed`,
`tree-failed`. It adds a quality issue and attempts a `capture.failure` event
without increasing any limit, even after detail capture stopped. If the
event cannot fit, the writer preserves step correlation in the bounded
quality summary as described in [Trace v1](trace-v1.md). Preserve the
original failure when reporting this additional diagnostic.

The phase, record, observe and attach commands accept optional boolean
`sensitive`. Recent retains a bounded step window. Streaming uses a bounded
writer queue. A dropped detail or storage error is reported independently of
`primaryOutcome`. Check status, `saved` and `quality` on completion.
OnFailure may discard a clean pass. Explicitly complete before destroy to
observe write failures. A timeout leaves outstanding writes with the writer.
Destruction attempts to finalize an open session with its existing primary
outcome or interrupted, then joins the writer.

## Recording and sequential Replay

`gua_testing_recording_v1` validates the entire document against the
Recording contract (`schema/recording.schema.json`) and its action semantics.
Version 1 contains semantic UI steps. Version 2 also permits game input.
An empty optional role label has the same meaning as an omitted label in
legacy recordings. Check fixed command constraints (including physical
codes, action IDs, shapes and text limits) before executing the first step.
Check live action registration, permissions and ranges at dispatch.
Offsets start at zero or later and never decrease. Each step's post-revision
must be at least its pre-revision. Sensitive values must use a `secretKey`
without the literal. The result contains `schemaVersion` and `stepCount`.
Result bytes hold the validated document as UTF-8 JSON.

`gua_testing_record_step_v1` accepts a confirmed successful act, game input
or release-all result. Append game input only to a v2 document. Its
preRevision and postRevision use 0 for unknown UI revision. Discard the
live confirmation and require a secret reference for sensitive values.
Supply its offset in milliseconds measured at dispatch, optional secret key
and optional portable wait condition. Read the validated step from result
JSON. C++ `Recording::append` accumulates such steps into a v1 document.
The existing typed .NET `GuaRecordingFile` retains its v1 format. Use
`GuaNativeReplay.ReplayLoopbackAsync` for a dedicated connection with a v1
or v2 document. Existing managed Replay retains host-specific execution and
async integration.

`gua_testing_import_diagnostics_v1` produces a validated UI v1 recording
in the result bytes. Pair the first enqueued operation with the last observed
event for its nonzero request ID. Include independent events with ID zero.
Use relative elapsed milliseconds or, for legacy records, the sequence.
The result JSON reports `stepCount`, `paired`, `unpaired` and
`legacyTiming`. An imported history is not proof of successful execution.

`gua_testing_timed_segment_v1(document, NULL)` checks and returns a
[Timed Segment v1](timed-segment-v1.md) plan as result JSON. Pass a non-null
conversion object to explicitly convert an input-only Recording v2. Supply
the plan's four millisecond fields and optionally `semanticValueTypes`
mapping action IDs to numeric value types. Never infer application times.
The caller owns the host clock, guarded input pump, cancellation and
cleanup. `gua_testing_timed_result_v1` validates a values-free result
envelope, including timing, unique correlation and outcome consistency,
and returns it as JSON. Trace enforces this after redaction for attachments
with schema `gua.timed-segment-result.v1`.

`gua_testing_replay_v1` accepts a client, the document, options and an
independent JSON object mapping secret keys to strings. Validation, input
permission, unsupported coordinate fallbacks and missing secrets are checked
before dispatch. A preflight error returns an error object. Keep secrets out
of labels, conditions, errors and persisted files.

* Set `timingMode` to `preferConditions` (default) or `preserveDelays`.
  Wait the difference between successive offsets, from zero for the first
  step. With preferConditions, a step with a condition waits for it instead
  of the delay. Use `visible:id`, `hidden:id`, `enabled:id`, `disabled:id`,
  `focused:id`, `unfocused:id`, `checked:id`, `unchecked:id`, `text:id:expected`
  or `value:id:expected`. Percent-encode UTF-8 segments, including literal
  colons and percent signs. Only hidden accepts an absent target.
* `timeoutMs` (1,000) and `pollMs` (10) apply to each condition and to each
  action. Require a fresh correlated successful completion for every step
  before advancing. Stop on the first failure or unknown outcome, including
  a session change. Ordinary Replay never schedules a timed segment.
* Enable mixed input explicitly with `allowGameInput:true`. Supply a
  `confirmedActionIds` array for actions the caller has confirmed. When
  reading MCP v2, any repeated `arguments.sensitive` must match the step.
  Accept a historical boolean `arguments.confirmed` on press or set, discard
  it before dispatch and use only the current caller's confirmations. Host
  authorization, capability and lease checks still apply. After an input
  attempt, use a separate `cleanupTimeoutMs` budget (default 1,000) to release
  the owner's inputs, even after cancellation. The host must continue pumping
  through owner loss and late completion. Disconnect cannot prove release.
* An execution report includes `stepCount`, `completedSteps`, `primaryStatus`
  and `steps` in attempt order. Each attempt has a zero-based `index`, `action`,
  `recordedRequestId`, `status` and live `result`. Use the live request ID for
  correlation. Read `cleanup` and `cleanupStatus` when present. A cleanup
  failure also fails an otherwise successful replay. Preserve any earlier
  primary failure and treat `sideEffectsUnknown` as unresolved.
