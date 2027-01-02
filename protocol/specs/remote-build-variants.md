# Remote build variants

This contract separates build purpose, immutable compiled availability, and
session authorization. A Release optimization configuration does not grant or
remove remote access by itself.

| Purpose | Explicit remote opt-in | Compiled remote ceiling |
|---|---|---|
| `shipping` (source default) | OFF | none; remote transport/dispatch excluded |
| `development` (Debug/Editor or development Release) | OFF / ON | none / Debug |
| `qa` (Release) | ON required | Debug; host may narrow to Player |
| `ai-player` (Release) | ON required | Player, immutable |

`GUA_ENABLE_REMOTE_AUTOMATION` defaults OFF. Select the purpose explicitly with
`GUA_DISTRIBUTION_FLAVOR`. Shipping+ON and QA/AI-player+OFF are errors. Distribution
variants require the actual Release configuration. Debug/Editor remote use is an
explicit development opt-in, never an effect of `DEBUG` alone.

Game mode `off` selects shipping and disables both native listener paths.
Game mode `testing` selects QA. Port-only startup and zero-initialized options
keep the legacy Loopback behavior. Only explicit Network options with a bind
address and a shared key enable Network, and each connection must authenticate
before receiving game data. Game mode `player` selects AI-player and retains
its Player-only Loopback listener. Even valid Network options are rejected.

Web exports use the [shared mode table](../../bindings/web/variants.json) and
have no network listener. The standalone game binds the selected mode, build
identity and SHA-256 of both the SDK JavaScript and WASM in its trusted entry.
It must verify both artifacts before executing either, and use the verified
bytes directly. A missing verifier or mismatch leaves the SDK inactive.
If the standalone game supplies its own WASM module, the trusted entry
also binds its SHA-256. It verifies the game module before starting the
SDK and passes the verified bytes to the game. A game module mismatch
prevents both from starting. An SDK mismatch still permits manual play.
Only an explicit game grant in a testing build can open the standalone
[Testing session](protocol.md#browser-native-webmcp). Godot Web retains its
engine-specific loader and Player-only browser port.

The compile gate applies to native shared and Godot embedded runtimes, WS and
WebMCP registration, and managed engine dispatch. Compiled-out bridge C ABI calls
remain compatibility stubs: start/running return false, URL is empty, stop/publish
are no-ops. The symbol's existence does not imply availability. Local observation,
publication, action queues, recording and clock APIs remain usable.

`gua_copy_build_info_json` and `gua_runtime_copy_build_info_json` return immutable
schema version 1 JSON: `flavor`, native `configuration`, `remoteEnabled`,
`remotePermissionCeiling`, `transports`, `sourceCommit`, and `buildId`. The Godot
binding exposes `get_build_info_json`; .NET exposes `GuaBuildInfo.GetJson()` and
`GuaRuntime.GetBuildInfoJson()`. Build identity is not an authorization grant or
game-build attestation. The engine export kind is recorded separately by staging.

An AI-player runtime starts in Player before any client/frame can be created.
An explicit Debug environment request fails creation. Profile setters, client
factories, reset and reconnect cannot elevate it. Core profile-aware Debug reads
are rejected; unscoped compatibility reads/actions use Player. Borrowing the
context or creating another core context does not remove the compiled ceiling.
Host publication of private state remains possible; consumer projection hides it.

Existing Player UI projection/allowlists and separate game-input authorization
continue to apply at enqueue and host consumption. AI-player core input defaults
to no capabilities; host-only `gua_set_player_game_input_capabilities` uses the
runtime capability bit layout. Runtime configuration synchronizes this mask, so
borrowed-core requests cannot evade revocation. Revoked holds receive cleanup,
including late completion. Host screenshot opt-in remains separate and is not
available as a remote setting. Debug-only remote clock and Spatial execution
handlers are excluded from AI-player builds; local clock/offline DTO APIs remain.

Normal Shipping cannot regain the missing implementation through environment,
arguments, settings or a bridge API call. AI-player cannot gain Debug through those
paths. This is a guarantee about Gua's supplied build and API paths, not arbitrary
game-defined IPC, code injection, or replacing the application with another build.

The [local Player and time-control pair](game-time-v1.md#local_playtest_v1)
requires a remote-enabled development or QA native build. The host explicitly
registers one simulation and supplies a fresh local key. A normal Player bridge
never starts the second listener. Neither AI-player nor Shipping includes that
listener, even if the launcher supplies ports and a key. Godot player, off and
Web exports also disable the adapter entry point.

The [Network Playtest pair](game-time-v1.md#network_playtest_v1) has the same
development/QA build restriction. It requires explicit Network binding, a
nonzero device UUID and two different keys. Both views are Player. Optional
TLS uses the same certificate chain and private key on both listeners. On shared
networks use WSS with a trusted certificate for the configured host. Plain WS
exposes keys and commands to interception or modification and requires an
explicitly trusted isolated network. Neither pair is a normal MCP control endpoint.

Final packaging checks purpose/availability/ceiling, actual native build-info,
managed compile constants and remote handler IL, and hashes of all packaged files.
Unknown, mismatched, stale or extra files fail closed. Shipping and AI-player
distribution jobs reject testing artifacts. Do not ship every variant and select
one through a runtime environment variable. Keep each variant's build/staging and
native dependency selection isolated.

Player-only clients may run Playtest scenarios that require only allowed Player
capabilities. They must not advertise or negotiate QA-only abilities. Failure to
connect is not proof of compiled-out functionality: offline identity is needed to
distinguish that case from startup/network failure. Playtest integration changes
are separate from this Gua implementation.
