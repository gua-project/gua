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

`gua_testing_execute_v1` takes a command object as defined by the SDK's
`schema/testing-command-v1.schema.json`. The monotonic `timeoutMs`
(default 1000, nonnegative) covers resolution, dispatch and completion as one
budget. The positive `pollMs` defaults to 10. A zero budget expires immediately.
The following operations use `op` to select the command.

| op | Required fields | Successful output |
| --- | --- | --- |
| tree, world, diagnostics, screenshot | none | corresponding host JSON |
| resolve | selector | one matching node |
| hidden | selector | absent or hidden |
| actionable | selector, action | one visible, enabled node publishing the action |
| act | selector, action, action-specific arguments | correlated successful completion |

Use a protocol selector object. Optional `filter` fields are boolean `focused`,
`selected`, `checked`, a published action name `byAction`, string `value`
and boolean `contains`. Hidden waits take no filter. For example,
`{"op":"act","selector":{"id":{"value":"start"}},"action":"click","timeoutMs":3000}`.
Actions use protocol names `click`, `focus`, `set_value`, `set_checked`,
`select`, `scroll` and `press_key`. Set `arguments` to the matching object
with `value`, `checked`, `deltaX` and `deltaY` with optional `scrollUnit`,
or `key` with optional `modifiers`. Mark sensitive input explicitly. Only
`press_key` may target `currentFocus:true` with the selector omitted.

`gua_testing_resolve_v1` consumes a before tree, query response and after
tree plus the filters above and an optional numeric Core `action`. The trees
must agree on session epoch, revision and nodes. A changed frame with identical
semantics is acceptable. An unstable read is pending. IDs must be unique.
Return `stable` and `ids`, and on a stable read include `visible`, `enabled`
and `actionPublished`. Multiple matches are ambiguous. The client resolves
again immediately before dispatch.

A successful enqueue is a receipt only. Never retry after dispatch. Poll the
same host session for that nonzero request ID. Within a client connection,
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
| record | Supply `stepId`, an event `type` and JSON `data`. |
| observe | Supply `stepId`, `channel`, `reason`, `availability`, `host` and optional `content` and `continuity` (default unverified). Host identifies `sourceId` and decimal string `sessionEpoch` with optional decimal string `frame` and `revision`. Returns `observationId`. |
| attach | Supply `stepId`, a `schema` identifier and JSON `content`. |
| primary | Fix the caller's `outcome` once. |
| flush | Request a bounded checkpoint. |
| complete | Finalize using `outcome` unless primary was set. |
| status | Inspect the manifest including outcome, sequence and quality, also after completion. |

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

`gua_testing_record_step_v1` accepts a confirmed successful act result.
Supply its offset in milliseconds measured at dispatch, optional secret key
and optional portable wait condition. Read the validated step from result
JSON. C++ `Recording::append` accumulates such steps into a v1 document.
The existing typed .NET `GuaRecordingFile` retains its v1 format. Use
`GuaNativeReplay.ReplayLoopbackAsync` for a dedicated connection with a v1
or v2 document. Existing managed Replay retains host-specific execution and
async integration.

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
