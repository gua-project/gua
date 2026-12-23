# Run after building the sample and the Godot extension. Keep both independent
# adapters out of each other's addon directories.
param([string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$managed = Join-Path $root 'examples/dotnet-godot'
$sample = Join-Path $root 'examples/godot-gdscript'
if (!$OutputDirectory) { $OutputDirectory = Join-Path $root 'build/dotnet-godot-composite' }
$addon = Join-Path $OutputDirectory 'addons/gua'
$bin = Join-Path $addon 'bin'
$assemblies = '.godot/mono/temp/bin/Debug'
$destination = Join-Path $OutputDirectory $assemblies
$scripts = Join-Path $OutputDirectory 'scripts'
$extensions = @(Get-ChildItem -LiteralPath (Join-Path $sample 'addons/gua/bin') -Filter 'gua_godot.*.debug.*' -File |
    Where-Object { $_.Extension -in '.dll','.so','.dylib' })
if (!$extensions.Count) { throw 'Build gua-godot for Debug first.' }
if (!(Test-Path -LiteralPath (Join-Path $managed "$assemblies/GuaGodotSample.dll"))) {
    throw 'Build the Godot .NET sample first.'
}
New-Item -ItemType Directory -Force -Path $bin,$destination,$scripts | Out-Null
& (Join-Path $PSScriptRoot 'stage-godot-addon-sources.ps1') -AddonDirectory $addon
foreach ($file in $extensions) { Copy-Item -LiteralPath $file.FullName -Destination $bin -Force }
foreach ($file in Get-ChildItem -LiteralPath (Join-Path $managed $assemblies) -File) {
    Copy-Item -LiteralPath $file.FullName -Destination $destination -Force
}
Copy-Item -LiteralPath (Join-Path $managed 'scripts/CompositeUi.cs') -Destination $scripts -Force
Copy-Item -LiteralPath (Join-Path $managed 'CompositeUi.tscn') -Destination $OutputDirectory -Force
Copy-Item -LiteralPath (Join-Path $sample 'scripts/composite_ui.gd') -Destination $scripts -Force
Copy-Item -LiteralPath (Join-Path $sample 'CompositeUi.tscn') -Destination (Join-Path $OutputDirectory 'Saves.tscn') -Force
(Get-Content -LiteralPath (Join-Path $managed 'project.godot') -Raw).Replace('res://Main.tscn', 'res://CompositeUi.tscn') |
    Set-Content -LiteralPath (Join-Path $OutputDirectory 'project.godot') -Encoding utf8NoBOM
Write-Host "Godot .NET composite UI project staged in $OutputDirectory"
