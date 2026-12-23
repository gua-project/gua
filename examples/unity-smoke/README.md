# Unity 6 runtime UI fixture

This is the complete Unity 6000.5.3f1 project used to verify the first supported
configurations: Windows x64, Linux x64, Intel macOS, and Apple Silicon macOS
with the Mono scripting backend. It references the
source UPM package in `bindings/unity` and creates UI Toolkit, uGUI, and
TextMeshPro controls without manual Gua node registration.

The rendered sample mirrors the Godot GDScript title flow at 1280x720. It
publishes stable `start`, `settings`, and `loading` ids: Settings intentionally
keeps the `title` screen unchanged, while Start Game switches the logical screen
to `loading` and displays `Loading...`. The Player keeps updating while in the
background so Inspector and MCP actions remain responsive.

Build the managed/native closure and UPM artifact:

```powershell
.\scripts\build-unity-package.ps1
```

Build a fixture Player through the public test-host API or Unity batch method:

```csharp
var player = UnityPlayerBuilder.Build(
    @"examples\unity-smoke\Assets\Scenes\GuaUnityFixture.unity");
using var host = UnitySceneTestHost.LoadRenderedPlayer(player);
var button = host.Context.FindNodeByRole("button", "Start Game");
host.Context.EnqueueClick(button);
```

The external integration tests are enabled with `GUA_UNITY_PLAYER` for a built
Player or `GUA_UNITY_SCENE` for Editor Play Mode:

```powershell
$env:GUA_UNITY_PLAYER = "$PWD\artifacts\unity-player\GuaUnitySmoke.exe"
dotnet test bindings/dotnet/tests/Gua.Unity.Integration.Tests
```

The fixture verifies adapter version reporting, automatic UI reflection,
request-correlated action completion after Unity listeners run, and rendered
PNG capture. Generated Unity directories, plug-ins, TMP Essential Resources,
players, packages, and logs stay out of git.

## Save management fixture

Run `dotnet test bindings/dotnet/tests/Gua.Unity.Integration.Tests --filter FullyQualifiedName~CompositeUi`
with either host setting above. The test selects `GUA_COMPOSITE_UI=toolkit`
or `ugui` and both Debug and Player observation profiles. The
[fixture](Assets/GuaCompositeFixture.cs) uses the UI Toolkit `TreeView`
controller's data IDs across recycling and reordering. The uGUI sample
registers a tree using `GuaUiNode.Tree` and `GuaUiNode.TreeItem`.

Both menus and modal overlays are owned by the game. Register the existing
`VisualElement` or `Transform` container with `GuaUnityAdapterRegistry.RegisterProvider`.
Describe the current subtree with `Menu`, `MenuItem`, `Dialog`, `Body`
and `Button`. Existing game buttons retain their real listeners. Keep the
returned registration alive until teardown and call `Dispose()`. Use a new
`Instance` reference when an overlay or command is replaced in place.
Direct-child scope separates duplicate OK buttons. Covered, disabled and
private controls are checked again before callbacks.

See the [action table](../../protocol/specs/composite-ui.md) and
[shared scenario](../../bindings/dotnet/tests/CompositeUiScenario.cs).
This flow was exercised in Windows x64 batch Play Mode and a desktop Mono
Player on Unity 6000.5.3f1. A WebGL fixture selected the same two modes at
startup and exercised the WebMCP tools in headless Chrome on Windows with a
test tool registry. Linux, macOS and mobile remain unverified.

# Game input fixture

The project uses Unity Input System 1.20.0 with both input backends enabled.
Its runtime fixture creates a `GuaGameInputMap` with semantic button, axis1d,
vector2, and text actions, and enables virtual keyboard, mouse, and standard
gamepad paths for integration tests.
