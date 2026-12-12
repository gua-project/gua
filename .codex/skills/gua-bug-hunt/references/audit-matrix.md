# Gua defect audit matrix

Select only lanes touched by the requested component or diff.

| Lane | Contract and implementation | High-signal failure classes |
| --- | --- | --- |
| Protocol/schema | `protocol/specs`, `protocol/schema`, fixtures | undocumented payload drift, invalid optionality, legacy incompatibility |
| Core C ABI | `native/gua-core/include`, `native/gua-core/src` | ABI size/version mistakes, staging-frame leaks, queue corruption, lock gaps |
| Runtime/bridge | `native/gua-runtime`, `native/gua-ws-bridge` | lifetime bugs, stale epoch acceptance, response correlation, disconnect races |
| C++ helpers | `native/gua-testing` | first-match ambiguity, stale snapshots, timeout and action-completion errors |
| .NET bindings | `bindings/dotnet/src` | P/Invoke layout mismatch, ownership/disposal, exception masking, reset leakage |
| ImGui adapter | `native/gua-imgui`, `examples/cpp-imgui` | unstable IDs, missing host events, incorrect visible/enabled/action state |
| Godot adapters | `native/gua-godot`, `examples/dotnet-godot`, `examples/godot-gdscript` | tree reflection drift, signal duplication, stale DLL/API mismatch, scene teardown |
| Unity 6 | [Adapter-Owned Reflection](../../../../protocol/specs/protocol.md#adapter-owned-reflection), `bindings/unity/Runtime`, `bindings/dotnet/src/Gua.Testing.Unity` | UI Toolkit, uGUI and TMP identity, event dispatch and teardown. Check `bindings/dotnet/tests/Gua.Unity.Integration.Tests/UnityIntegrationTests.cs` against `examples/unity-smoke` for duplicate labels, covered targets and stale controls. Distinguish Editor Play Mode from desktop Mono Player and packaged UPM. |
| World Object Tree | [World Object Tree v1](../../../../protocol/specs/protocol.md#world-object-tree-v1), `protocol/schema/world-object-tree.schema.json`, `native/gua-core/src/gua.cpp`, `packages/world-tools` | Reject invalid frames atomically. Project before querying or resolving proximity references. Hidden changes must not leak via counts or revisions. Check `native/gua-core/tests/state_model_tests.cpp`, `packages/world-tools/test` and Inspector UI/world epoch agreement. |
| WebMCP | [Browser-native WebMCP](../../../../protocol/specs/protocol.md#browser-native-webmcp), `packages/webmcp/src`, `examples/godot-gdscript/addons/gua/gua_webmcp_bridge.gd`, `bindings/unity/Runtime/Plugins/WebGL/GuaWebMcp.jslib` | Keep the bridge page-local and Player-only even with a Debug Inspector. Check registration, capabilities, correlated host completion, abort and timeout races in `packages/webmcp/test` and the affected browser export. |
| Remote build variants | [Build contract](../../../../protocol/specs/remote-build-variants.md), `cmake/GuaRemoteBuild.cmake`, `native/gua-runtime`, `bindings/unity/Runtime/GuaUnityCompiledBuild.cs` | Check native and managed WebSocket variants with `scripts/test-remote-build-variant.ps1` (add `-WithGodot` for embedded builds). Check identity and excluded bridge files with `scripts/verify-remote-build.ps1`. Use `scripts/verify-unity-variant-package.ps1` for Unity IL and .jslib inclusion. Check WebMCP registration separately in browser exports (`scripts/verify-observe-web-export.ts` uses a test registration host). Inspect offline build info and handlers. Connection failure alone proves nothing about compilation. |
| MCP | `packages/mcp` | tool/schema mismatch, unsupported command claims, timeouts, lost bridge errors |
| Inspector | `packages/inspector` | stale push/poll ordering, incorrect node state rendering, reconnect state leaks |
| Visual/recording | `Gua.Testing.Visual`, screenshot and recording schemas | implicit resize, mask denominator errors, secret retention, nondeterministic replay |
| Game input | game-input schemas, core/runtime queues, engine input adapters, MCP, Inspector, recording | owner cleanup gaps, lease escape, consume/complete races, device-index drift, unsupported advertised codes, confirmation bypass |

## Remote exposure checks

- Shipping defaults to remote off and excludes dispatch. Development/Editor
  needs explicit opt-in for a Debug ceiling. QA Release requires remote on
  with a Debug ceiling that hosts may narrow. AI-player Release requires remote
  on with an immutable Player ceiling, including borrowed contexts and resets.
- Check compatibility stubs, reconnects, settings and environment overrides.
  Keep Loopback as the default listener mode where enabled. Network requires
  explicit configuration and authentication before game data. AI-player
  rejects Network. Check packaging rejects stale or mixed variants.

## Cross-boundary invariants

- A published frame is atomic; readers never observe staging data.
- `sessionEpoch`, `frameSequence`, and `revision` have distinct meanings.
- Trace schema, C ABI, bindings, adapters, bridge, clients, recording and tests.
  Enqueue only accepts work. Verify consumption, host execution, correlated
  completion and any required observed state separately.
- Keep results bounded and one-shot. Polling, cleanup and other clients must
  never consume unrelated completions.
- Unknown state stays omitted; observed false is not the same as unsupported.
- Sensitive action values never enter logs, diagnostics, history, errors,
  recordings or review artifacts. Preserve safe replay references.
- Strict reset is all-or-nothing and stale remote epochs cannot mutate state.
- Adapter-owned reflection follows the host UI rather than manual semantic
  restatement.
- MCP and Inspector do not own runtime state.
- Game input is owner-bound and lease-bounded; disconnect, dispose, reset, and
  expiry neutralize held state without destroying already-consumed requests'
  correlated completion path.
- Validate epoch, timing, cancellation and correlation before specialized
  dispatch. Reauthorize owner, session, visibility, current policy, capability,
  confirmation and Action Map at host consumption, even after enqueue checks.
- Advertised W3C keyboard codes, pointer controls, gamepad controls, and device
  indexes have one consistent contract across schemas, validators, adapters,
  Inspector, MCP, and recording.

## Bounded verification menu

Choose the smallest commands that exercise the suspected defect:

```powershell
bun run check
cmake --preset windows-msvc-debug
cmake --build --preset windows-msvc-debug --target gua
ctest --test-dir build/windows-msvc-debug --output-on-failure
dotnet test bindings/dotnet/tests/Gua.Selector.Tests/Gua.Selector.Tests.csproj
dotnet test bindings/dotnet/tests/Gua.Visual.Tests/Gua.Visual.Tests.csproj
```

For adapter defects, prefer the relevant existing sample smoke path. Do not
launch every engine or package when a narrower target proves or disproves the
hypothesis.
