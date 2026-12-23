param(
    [Parameter(Mandatory)][string]$Directory,
    [Parameter(Mandatory)][string]$Version
)
$ErrorActionPreference = 'Stop'
$ids = 'Gua.Core', 'Gua.Runtime', 'Gua.Stride', 'Gua.Testing', 'Gua.Testing.Godot', 'Gua.Testing.Unity', 'Gua.Testing.Stride',
       'Gua.Testing.Snapshots', 'Gua.Testing.Visual', 'Gua.Testing.Recording'
$expected = @($ids | ForEach-Object { "$_.$Version.nupkg" })
$actual = @(Get-ChildItem -LiteralPath $Directory -File -Filter '*.nupkg' | ForEach-Object Name)
if ($actual.Count -ne $expected.Count -or (Compare-Object $expected $actual -CaseSensitive)) {
    throw "Expected exactly $($expected.Count) release packages for $Version. Found: $($actual -join ', ')"
}
