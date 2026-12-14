# Gua Godot Sample

This is an experimental v0.5 C# runtime sample for Godot 4.7. It demonstrates
basic semantic tree reflection, screenshots, and button clicks; it is not
feature-equivalent to the GDScript adapter.

For new integrations, including .NET-enabled Godot projects, use the
`examples/godot-gdscript/addons/gua` addon as the recommended runtime adapter.
Godot projects can use that GDScript addon alongside C# game scripts. Keep this
sample when evaluating an all-C# integration or the lower-level managed runtime
bridge, but do not treat it as the complete Godot adapter.

It uses the C# addon in `addons/gua`, which wraps the shared native
`gua_runtime` bridge. The same native bridge owns the Gua core context and the
Inspector WebSocket server, so the C# sample does not ship a separate managed
bridge implementation.

## Shared composite UI scene

For the same [save management scenario](../godot-gdscript/README.md#save-management-scene)
in Godot .NET, first build this project and the Debug GDExtension, then run
`./scripts/stage-dotnet-godot-composite-ui.ps1` from the repository root.
The [C# loader](scripts/CompositeUi.cs) opens the shared scene using the
packaged GDScript adapter in the staged project. This keeps one adapter and
one bridge per game. The all-C# sample's original scene supports basic
buttons and does not advertise the tree, popup or dialog features.

```powershell
$env:GUA_GODOT_COMPOSITE_PROJECT = "$PWD\build\dotnet-godot-composite"
$env:GODOT_EXECUTABLE = $env:GODOT_DOTNET_EXECUTABLE
dotnet test bindings/dotnet/tests/Gua.Godot.Visual.Integration.Tests --filter FullyQualifiedName~CompositeUi
```

Set `GODOT_DOTNET_EXECUTABLE` to Godot 4.7 .NET before running the example.
This path was exercised on Windows x64 headless. Other platforms remain
unverified for this scenario.

Build the managed project:

```powershell
dotnet build examples/dotnet-godot/GuaGodotSample.csproj -v:minimal
```

The project build also builds and copies the native `gua_runtime.dll` into the
Godot C# output directory and `addons/gua/bin` on Windows.

Run the project from the .NET-enabled Godot 4.7 editor. The sample starts the
Inspector bridge inside the running game process on:

```text
ws://127.0.0.1:8765
```

Connect Gua Inspector to that URL while the game is running. The sample attaches
the Gua adapter to the root Godot `Control`; the adapter collects standard
labels and buttons into the semantic UI tree, publishes snapshots, observes
button clicks, and dispatches Inspector `click_node` requests through the normal
Godot button signal.

Game logic that explicitly participates in virtual-time control can use
`GuaGodotRuntime.Clock.Schedule(...)` or its double-precision `Tick` event. The
sample pumps that clock from Godot's monotonic
microsecond counter, so changing `Engine.TimeScale` does not freeze or scale the
running Gua clock. Godot timers and other engine-native time sources remain
outside GuaClock control.
