param([Parameter(Mandatory)][string]$Archive,[Parameter(Mandatory)][string]$Godot,[Parameter(Mandatory)][string]$ReleaseTemplate,[Parameter(Mandatory)][string]$OutputDirectory)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
if(Test-Path $OutputDirectory){throw 'Use a new acceptance directory.'}
$out=(New-Item -Type Directory $OutputDirectory).FullName
$project=Join-Path $out 'project'
Expand-Archive $Archive $project
dotnet build "$root/tools/Gua.ProcessLoadProbe" -c Release --nologo -v quiet
if($LASTEXITCODE){throw 'Cannot build the native load observer.'}
$probe="$root/tools/Gua.ProcessLoadProbe/bin/Release/net10.0/Gua.ProcessLoadProbe.dll"
Copy-Item "$root/native/gua-godot/tests/game_owned_policy_fixture.gd" "$project/fixture.gd"
@'
[gd_scene load_steps=2 format=3]
[ext_resource type="Script" path="res://fixture.gd" id="1"]
[node name="Fixture" type="Control"]
script=ExtResource("1")
'@ | Set-Content "$project/fixture.tscn"
$template=(Resolve-Path $ReleaseTemplate).Path.Replace('\','/')
@"
[preset.0]
name="Windows"
platform="Windows Desktop"
runnable=true
export_filter="all_resources"
include_filter=""
exclude_filter=""
[preset.0.options]
custom_template/release="$template"
binary_format/embed_pck=true
"@ | Set-Content "$project/export_presets.cfg"
@'
config_version=5
[application]
config/name="Standard Gua SDK"
run/main_scene="res://fixture.tscn"
[editor_plugins]
enabled=PackedStringArray("res://addons/gua_game_build/plugin.cfg")
[gua]
remote_mode="testing"
[rendering]
renderer/rendering_method="gl_compatibility"
'@ | Set-Content "$project/project.godot"
$settings="$project/project.godot"
foreach($mode in 'testing','off','player'){
    $config=Get-Content $settings -Raw
    # Godot omits the entire section when off equals the registered default.
    if($config -notmatch '(?m)^\[gua\]') { $config += "`n[gua]`nremote_mode=`"off`"`n" }
    ($config -replace 'remote_mode="(testing|off|player)"',"remote_mode=`"$mode`"") | Set-Content $settings
    if($mode -eq 'testing'){
        & $Godot --headless --editor --path $project --quit-after 120 *> "$out/first-open.log"
        if($LASTEXITCODE){throw 'Standard Editor startup failed.'}
    }
    & $Godot --headless --editor --path $project --import *> "$out/$mode-import.log"
    if($LASTEXITCODE){throw "Import failed: $mode"}
    $product=(New-Item -Type Directory "$out/$mode").FullName
    & $Godot --headless --path $project --export-release Windows "$product/game.exe" *> "$out/$mode-export.log"
    if($LASTEXITCODE -or !(Test-Path "$product/game.exe")){throw "Export failed: $mode"}
    $files=@(Get-ChildItem $product -Recurse -File | Where-Object Name -like '*gua*.dll')
    if($files.Count -ne 1 -or $files[0].Name -ne 'gua.dll'){throw "Unexpected exported SDK files: $mode"}
    & dotnet $probe "$product/game.exe" "$out/$mode-native.json" --headless --quit-after 650 --log-file "$out/$mode-game.log"
    $result=Get-Content "$out/$mode-native.json" -Raw|ConvertFrom-Json
    if($LASTEXITCODE -or $result.childExitCode -ne 0 -or @($result.guaNativeLoads).Count -ne 1 -or (Get-Content "$out/$mode-game.log" -Raw) -notmatch "GAME_OWNED_GODOT_SUCCESS: $mode"){throw "Exported game failed: $mode"}
    if($mode -eq 'off'){
        $on=Get-Item "$project/addons/gua/.variants/testing/addons/gua/bin/*windows.release.x86_64.dll"
        Copy-Item $on $files[0].FullName -Force
        & dotnet $probe "$product/game.exe" "$out/swap-native.json" --headless --quit-after 60 --log-file "$out/swap-game.log"
        $result=Get-Content "$out/swap-native.json" -Raw|ConvertFrom-Json
        if($LASTEXITCODE -or @($result.guaNativeLoads).Count -ne 0 -or $result.timeline -notcontains 'GamePolicy: integrity verification refused.'){throw 'ON replacement was not refused before load.'}
    }
}

# Exercise the editor toggle used by the Plugins settings panel.
'extends Control' | Set-Content "$project/fixture.gd"
$toggle = New-Item -ItemType Directory "$project/addons/test_restore"
@'
[plugin]
name="Test standard restore"
description=""
author="Gua"
version="1"
script="restore.gd"
'@ | Set-Content "$toggle/plugin.cfg"
@'
@tool
extends EditorPlugin

func _enter_tree() -> void:
    call_deferred("restore_standard")

func restore_standard() -> void:
    if EditorInterface.is_plugin_enabled("gua_game_build"):
        EditorInterface.set_plugin_enabled("gua_game_build", false)
        ProjectSettings.save()
'@ | Set-Content "$toggle/restore.gd"
$config = Get-Content $settings -Raw
$config.Replace('"res://addons/gua_game_build/plugin.cfg"', '"res://addons/gua_game_build/plugin.cfg", "res://addons/test_restore/plugin.cfg"') | Set-Content $settings
& $Godot --headless --editor --path $project --quit-after 120 *> "$out/restore.log"
$addon = "$project/addons/gua"
if ($LASTEXITCODE -or (Test-Path "$addon/.standard/active-descriptor.txt") -or (Get-Content $settings -Raw) -match '(?m)^GuaGamePolicy=') {
    throw 'Disabling Game Build did not restore the standard addon.'
}
foreach ($name in 'gua.gdextension','gua_auto_adapter.gd','gua_observe_owner.gd','gua_composite_ui.gd','gua_spatial.gd','gua_webmcp_bridge.gd') {
    $backup = if ($name -eq 'gua.gdextension') { 'descriptor.txt' } else { "$name.txt" }
    if ((Get-FileHash "$addon/$name").Hash -ne (Get-FileHash "$addon/.standard/$backup").Hash) {
        throw "Standard asset was not restored: $name"
    }
}
