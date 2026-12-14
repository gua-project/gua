# Gua GDScript Sample

This sample uses the Gua Godot GDExtension from GDScript on Windows x64,
Linux x64, Intel macOS, Apple Silicon macOS, and Godot Web.

The packaged Godot Web addon contains configuration-specific GDExtensions for
both Debug and Release exports. The included `Web` export preset enables
`Extension Support`, so Godot selects the matching
`gua_godot.web.debug.wasm32.wasm` or `gua_godot.web.release.wasm32.wasm` file.

Build either configuration with Emscripten available on `PATH`:

```powershell
scripts/build-web-native.ps1 -Configuration Debug
scripts/build-web-native.ps1 -Configuration Release
godot --headless --path examples/godot-gdscript --export-release Web build/web/index.html
```

Serve the export over HTTP(S) with cross-origin isolation headers when required
by the browser. The loaded extension installs `window.__guaGodotWebPort` in the
same page for `gua-webmcp`; semantic actions resolve only after their
request-correlated host completion.
The syntax workflow launches the Release export in headless Chromium and verifies
that this port returns the Player UI tree, completes a correlated click on the
explicitly allowed `start` button, exercises the Player-authorized `jump` game
action added with the game-input API, and publishes the resulting `loading` screen.

## Save management scene

After building the extension, run `godot --path examples/godot-gdscript CompositeUi.tscn`
from the repository root. [The scene](scripts/composite_ui.gd) uses an ordinary
`Tree` with a hidden root and column-zero model keys, a `MenuButton` with
embedded submenus, and nested confirmation dialogs. The menu emits its
normal command ID. Check state, deletion and cancellation are game callbacks.
Use `item.set_metadata(0, save_id)` for persistent row IDs and
`menu.set_item_metadata(index, {"gua_id": "delete"})` when a command key is
ambiguous. Separators have no action. `OptionButton` keeps its selection API.

For custom panels, [the smoke test](scripts/gua_composite_smoke.gd) shows
`register_ui_provider`, `Ui.tree_item` and unregistering. Give a new
`lifetime` to an in-place replacement. `scripts/run-godot-smoke.ps1` exercises
stale requests, permissions and signal cleanup in Godot 4.7.
See the [action table](../../protocol/specs/composite-ui.md) and
[shared scenario](../../bindings/dotnet/tests/CompositeUiScenario.cs).
On Windows x64, set `GODOT_EXECUTABLE` to the Godot 4.7 console executable
and run `bun test ./tests/composite-ui/engine.test.ts` from the repository
root to exercise Inspector and MCP. Set `GUA_COMPOSITE_GODOT_PLAYER` to a
desktop export with the save scene as its main scene to exercise the packaged player.
The Web export was tested in headless Chrome on Windows with a test WebMCP
registry. Linux, macOS and mobile remain unverified for this scenario.

## Opt-in visual capture

`GuaAutoAdapter.capture_viewport_screenshot()` reads the current viewport after a
rendered frame, encodes it as PNG, and publishes it through the existing Gua
screenshot payload. It is never called automatically by polling. An explicit
`capture_screenshot` bridge request schedules one readback after the next drawn
frame; concurrent pending requests share that readback. The headless smoke covers
button, text input, checkbox, and select semantics plus PNG capture; managed
`Gua.Testing.Visual` tests own baseline comparison policy, while
`Gua.Testing.Recording` owns semantic recording and correlated replay.

Game input is opt-in. Call `configure_game_input_actions(...)` with the actions
the game intends to expose, and call `enable_raw_input()` only after the
adapter's main-thread pump is active. The adapter emits
`game_input_action_changed`, exposes `get_game_input_action_value(id)`, injects
raw events through `Input.parse_input_event`, and releases held values when the
lease or session ends.
Both methods deny Player/Public Agent transports by default. Pass
`allow_player_agents=true` only for the Semantic and Raw capability groups that
the game intentionally exposes to WebMCP; Debug Inspector access remains a
separate host opt-in.
In a Web export, the page-local WebMCP bridge advertises only those initialized
capabilities. It creates a private game-input owner and releases all input on
abort, timeout, bridge replacement, adapter disposal, or tool unregister.
Because Godot's dummy headless renderer has no viewport texture, the smoke injects
a deterministic `Image`; normal runtime calls omit that test-only argument and
capture `Viewport.get_texture().get_image()`.

Use a normal run to compare without baseline mutation. Set
`GUA_UPDATE_BASELINES=1` only for an intentional update, and change a rendered
control to exercise the diff-failure artifact path.

The opt-in .NET integration test joins real viewport readback, the WebSocket
screenshot payload, baseline comparison, and semantic recording/replay. It opens
a real Windows renderer and is skipped unless explicitly enabled:

```powershell
$env:GODOT_EXECUTABLE = 'C:\path\to\Godot_v4.7-stable_win64_console.exe'
$env:GUA_GODOT_REAL_RENDERER_TEST = '1'
dotnet test bindings/dotnet/tests/Gua.Godot.Visual.Integration.Tests/Gua.Godot.Visual.Integration.Tests.csproj
```

The test uses the explicit `windows-gl-compatibility` baseline variant in a temporary
directory, exercises update/match/intentional-diff runs, and verifies the four
failure artifacts plus sensitive-value redaction. It deliberately does not run
with `--headless`; the deterministic injected-image smoke below remains the fast
dummy-renderer protocol check.

Build the native extension first:

```powershell
cmake --preset windows-msvc-debug
cmake --build --preset windows-msvc-debug --target gua-godot
```

Then open this directory in the Godot 4.7 editor. The extension exposes
`GuaContext` to GDScript through `addons/gua/gua.gdextension`, and
`addons/gua/gua_auto_adapter.gd` provides the standard-Control auto collector.
Game scripts should instantiate the adapter from an explicit preload instead of
depending on Godot's global `class_name` registration order:

```gdscript
const GuaAutoAdapterScript := preload("res://addons/gua/gua_auto_adapter.gd")

var ui := GuaAutoAdapterScript.new()
```

For Player-profile exposure, controls accept `gua_agent_exposure`,
`gua_agent_field_rules`, and `gua_agent_allowed_actions` metadata. World objects
use the corresponding `gua_world_agent_*` keys. Rules are dictionaries such as
`{"path": "text", "mode": "redact"}` or
`{"path": "position.x", "mode": "quantize", "quantum": 100.0}`.
World find/wait requests can include `relativeToObjectId`, `maxDistance`, and an
optional positive `limit`. Godot positions and the radius use Godot world units;
the native core performs XY distance for Node2D and XYZ for Node3D after Player
projection.

## Virtual clock integration

Only game logic that uses the adapter's clock can be paused or advanced by Gua.
Replace the native `Timer` or per-frame time source in each target subsystem
with `ui.clock_schedule(...)` or the `ui.clock_tick` signal:

```gdscript
# Game-side integration. This callback now follows GuaClock time.
ui.clock_schedule(2000.0, _show_message)
ui.clock_tick.connect(_update_countdown)
```

Calling `clock_install` from a test, MCP, or Inspector activates the shared
virtual clock. It does not automatically attach GuaClock to existing `Timer`,
`SceneTreeTimer`, animation, physics, or audio logic.

The adapter resolves the native `GuaContext` class through `ClassDB` when it is
first used. If the GDExtension is not loaded, or if the vendored DLL is stale and
does not expose a required method such as `consume_click_request`, the adapter
prints an actionable error and stops before Godot raises a generic invalid-call
error. Rebuild the vendored DLL with:

```powershell
cmake --build --preset windows-msvc-debug --target gua-godot
```

Run the project from Godot. The sample starts the Inspector bridge inside the
running game process on:

```text
ws://127.0.0.1:8765
```

Connect Gua Inspector to that URL while the game is running. If the bridge cannot
listen, Godot prints a `Failed to start Gua Inspector bridge` warning, usually
because another process already owns the port or the native extension was not
rebuilt.

The sample attaches `GuaAutoAdapter` to the root Godot `Control`; the adapter
collects standard controls into the semantic UI tree and dispatches semantic
actions through the real controls. The v1 matrix covers focus, `LineEdit` /
`TextEdit` / slider values, checkbox state, `OptionButton` / `ItemList` /
`TabContainer` selection, `ScrollContainer`, and key input. Controls also reflect
detailed state where Godot exposes it: caret/selection, scroll offset/max, numeric
range value/min/max, and selected index. Unsupported fields are omitted and observed
zero is retained. Every requested host operation emits an observed result carrying
the same `requestId`.

`GuaAutoAdapter.reset_context()` resets the shared runtime context and its
temporary control/request-dispatch caches as one operation. Strict reset first
checks pending/in-flight requests and unconsumed events and changes nothing when
it reports a leak. The default preserves logs and screenshots; all clients of
the same runtime observe the new `sessionEpoch`.

Call `GuaAutoAdapter.dispose()` before dropping the adapter. It neutralizes
injected input, disconnects adapter-managed signals, stops the Inspector bridge,
and releases the native context deterministically.

For a headless smoke check of the load-order-safe path:

```powershell
.\scripts\run-godot-smoke.ps1 -GodotExecutable 'C:\path\to\Godot_v4.7-stable_win64_console.exe'
```

Run the command from the repository root. The wrapper keeps Godot's temporary
`user://` data under the ignored `build/` directory, avoiding a Godot 4.7
Windows access violation when `%APPDATA%` is not writable.
It writes Godot's log inside the repository, disables the crash handler for
deterministic headless failures, and terminates a stalled smoke process after
two minutes. Override the executable with `GODOT_EXECUTABLE` or
`-GodotExecutable` when needed.
