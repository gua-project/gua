# Gua Rust SDK

A Rust game can publish its UI and selected World Objects to Inspector, MCP
and external tests. A Rust test can drive an existing Gua game. Neither
requires a particular renderer, audio library, engine or async executor.

## Install for development

Use a matching `gua-rust-<rid>-v<version>.zip` from the
[project releases](https://github.com/gua-project/gua/releases) or the
`gua-testing-sdk-<rid>` workflow artifact for the revision under test.
Check the archive against its trusted release or CI provenance before
building. Use stable Rust (edition 2024) and that platform's native linker.
Extract the archive to `../gua-sdk` next to the Cargo application. This is
a path dependency. No crates.io publication, .NET installation, CMake or
binding generator is required by the application.

```toml
[dependencies]
gua-sdk = { path = "../gua-sdk" }
```

For an external test, change that one dependency to
`gua-sdk = { path = "../gua-sdk", features = ["testing"] }`.

| Feature | Additional API |
| --- | --- |
| default | Context, Runtime, UI, World, Observe, spatial queries, actions, input, clock, Inspector bridge |
| `testing` | Local and loopback clients, TestHost, Locator, Trace, diagnostics, recording, replay and comparisons |
| `network` | Testing and authenticated network clients with TLS or explicit trusted LAN transport |
| `schemas` | Offline schema validation and resources. With Testing, profile-checked Trace projections |
| `execution` | Network, verified builds, device reservations, process launch/attach and remote profiles |

Use `cargo run` or `cargo test` for local development. Cargo sets the native
library search path for these commands. To check the extracted SDK itself,
run `cargo test --locked --all-features --lib` in its root directory.
For a standalone executable, copy
the platform libraries from `native/` next to the executable and configure
its loader as shown below. Include `gua_testing` only for test processes.
Keep the license files with redistributed assets.

| RID | Rust target | Libraries | Loader |
| --- | --- | --- | --- |
| win-x64 | x86_64-pc-windows-msvc | gua.dll, gua_runtime.dll, gua_testing.dll | Executable directory |
| linux-x64 | x86_64-unknown-linux-gnu | libgua.so, libgua_runtime.so, libgua_testing.so | Link with `-C link-arg=-Wl,-rpath,$ORIGIN` |
| osx-x64 | x86_64-apple-darwin | libgua.dylib, libgua_runtime.dylib, libgua_testing.dylib | Link with `-C link-arg=-Wl,-rpath,@executable_path` |
| osx-arm64 | aarch64-apple-darwin | Same dylibs from the arm64 archive | Same as Intel macOS |

Pass the link option via `RUSTFLAGS` before building the executable. Quote
the value literally so the shell preserves `$ORIGIN`. The build script
checks the RID, crate version, ABI version and selected file digests.
Safe constructors check the identity of the loaded native libraries too.
Keep all files from the same build. The hashes detect mixing or damage and
are only as trustworthy as the archive. These builds enable remote automation
for development. Do not ship them in a production game.

## Run both ends

From the extracted SDK, use two terminals. Start a fresh game for each test.

```sh
cargo run --locked --example game -- 8765
```

```sh
cargo run --locked --features testing --example test -- 8765
```

The game prints `READY`, then `COMPLETED <id>` after the click. The test
requires a completion with that request ID and session epoch, then reads
the `ready` node and the single `hero` whose `playing` state changed.
Stop the host with Ctrl+C. The default listener is on `127.0.0.1`.
Inspector and MCP can use the same bridge. The example handles a
screenshot request with the explicit `headless` result.

* Adapt [the game loop](examples/game.rs) on the game thread. Publish a
  complete UI frame, including disabled controls. Explicitly register only
  observable World Objects. Pump actions even while paused. Call `succeed`
  after applying an action, or `fail` with its host error. A dropped action
  guard reports a failure. Send owned data or clock deltas to wgpu or cpal
  via your own queues and keep native calls off the audio callback.
* `--input` enables the sample's virtual keyboard and `jump` action. No OS
  input is injected. Limit each grant, set player permissions separately,
  tick leases on unscaled time and process owner cleanup. The shutdown
  closure must synchronously neutralize outstanding input. A disconnect
  or timeout never proves release. Inspect cleanup and host state.
* `--network` is an explicit localhost-only cleartext fixture. It reads a
  64-hex-digit `GUA_SAMPLE_NETWORK_KEY` from the environment. For network
  tests use `Client::network` with `NetworkSecurity::Tls`, the expected
  server name and system roots or a private CA. The server must support
  TLS or use a trusted TLS endpoint. There is no plaintext retry.
* [The test](examples/test.rs) uses `Deadline::connect_loopback` for
  bounded startup discovery. Check required capabilities before use.
  A `Locator` stores a query. Resolution, auto-wait and dispatch use the
  latest frame. `act_async` returns a `Pending` you can await or join.
  Use a worker for local actions while the host thread pumps completions.
  Dropping a pending operation cancels and joins it. It does not undo a
  host action. A custom `Client::background` closure must honor its `Wait`.
* To drive the host between dispatch and completion, call `Locator::enqueue`
  or `enqueue_guarded`. A `UiReceipt` provides the request ID and epoch.
  Use `poll` for one attempt (`None` means pending) or `wait` for a bounded
  wait. Only confirmed success can be appended to a recording. Use
  `Client::next_event` only when you own the whole event queue.
* `Client::enqueue_input` returns an exclusive `InputReceipt`. Pending
  input keeps the client busy. Dropping a pending receipt disconnects
  the owner and leaves cleanup unconfirmed. After a successful hold, use
  `release_inputs` and inspect the host result before dropping the client.
* A successful comparison call can report a mismatch. Check `require_match`
  or inspect `matched` and the diff. Baseline updates require explicit
  `BaselineMode::Update`. Keep screenshots and traces in a private artifact
  directory. Authorize observations before capture and supply known secrets
  for redaction. Trace recording attachments are projections. Use a separate
  `Recording::save` file for replay. Check the primary result, storage status
  and reader issues independently.

## Composite UI

Use `runtime.enable_ui_features(&[UiFeature::TreeItems, UiFeature::Dialog])?`
before starting a bridge that handles those controls. `UiFeature::PopupMenu`
adds runtime menus. A local `Context` needs no negotiation.
Publish with `Node::bind(nonzero_generation)` and `publish_bound`. Keep
the same key when sorting and replace the generation on rebinding. Use
`consume_next` for a single queue and finish each request once.

The original `tree` read returns v2. `tree_v3` exposes `treeitem`, branch
expansion and dialog modality. In the testing feature, use
`Locator::role("treeitem").expanded(false)`, `expand`, `collapse` and
`select_item`. Use ordinary clicks on menu items and scoped buttons.
The `Action` and `Gesture` enums add `Expand` and `Collapse`. Consumers
matching every variant need to handle the new cases when updating.

## Observing an operation

Use `Trace::watch_observations` on a context or `watch_remote` on a
dedicated client. Call `poll` at the desired operation boundaries. A
separate `snapshot` reads current published values without moving the
cursor. Check the error on a gap or session reset. `resubscribe` starts
a new interval. A lost connection needs a new client.

For Debug diagnostics, scope `Trace::watch` or `watch_client` around the
operation. The watcher skips history that predates it. Call `capture`
during longer runs to stay within the 256-fact journal. `act` on the
watched client binds the locator request to its observed host phases.
For explicit steps, `correlate` needs the actual receipt, epoch and input
owner. Call `finish` after cleanup and before `Trace::complete`. Drop
attempts a last capture. There is no background reader of game-thread
state. `Trace::assertion` preserves the original result or panic.

## Device execution

With `execution`, pass a `Product` source and a device-session factory to
`ExecutionHost::run`. Point the product root and reservation directory at
trusted locations. Use `LocalProcess` to launch or attach by PID and
`RuntimeSession` with `StartMode::AttachRuntime` for a provisioned endpoint.
Registration checks authentication and the single expected playtest-build
marker before saving a profile. The file contains a key reference. Resolve
it in the host key store and return the bytes directly to the SDK.

On macOS, `IosDevice::open(profile, "org.example.game",
MacRuntimeKeyStore::read, None)` uses Xcode and the
`Gua.Playtest.RuntimeNetwork` Keychain service. Launch requires a signed
`.app` with its executable at the root. AttachRuntime skips installation
and termination. A launch waits for the TCP listener within a ten-second
connection budget. Authentication is attempted once. A key provider can
block independently of this budget. If device cleanup is unconfirmed,
inspect the device before removing its reservation.

## Ownership and errors

The private bindings are generated on each target from the C headers.
Rust strings use UTF-8. Interior NULs are rejected. Input buffers are
borrowed only for the call. Copied JSON and strings are owned. A
`Report::bytes` slice borrows its native result, whose destructor releases
the allocation. Each handle has one owner or an explicitly shared lifetime.
Contexts and Runtime stay on their host thread. Local tests can retain a
standalone Core context. A Runtime uses the actual bridge for remote tests
so that the host's observation profile and input owner are enforced.

Testing serializes a client and rejects concurrent operations on it.
Cancellation tokens can cross threads. Use a separate client per worker.
No Rust callback unwinds through a C frame. The host polls queues and runs
user code on the Rust side. `Error` carries the operation, status, request
ID and structured details. Codes belong to the API being called. Debug and
Display omit details, which can contain observations. Never log arbitrary
payloads or credentials. Check `hostConfirmed` and the next observed state
separately. Do not retry an uncertain side effect.

## Building in this repository

The SDK archive includes generated bindings and native libraries.
For checkout development, use the matching CI build or run
`scripts/stage-rust-sdk.ps1` after staging the development Release binaries
and the offline viewer from the same commit. Only staging needs libclang.
Point `GUA_RUST_SDK` at the extracted SDK root and use
`cargo test --manifest-path bindings/rust/Cargo.toml --locked --all-features --all-targets`.
Unset that variable when testing a downloaded crate. See the
[compatibility matrix](https://github.com/gua-project/gua/blob/main/docs/rust-sdk.ja.md)
and [Testing ABI](https://github.com/gua-project/gua/blob/main/protocol/specs/testing-abi-v1.md).
