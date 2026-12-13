param(
    [Parameter(Mandatory)][string]$BuildDirectory,
    [Parameter(Mandatory)][string]$NativeDirectory,
    [Parameter(Mandatory)][ValidateSet('win-x64','linux-x64','osx-x64','osx-arm64')][string]$Rid,
    [Parameter(Mandatory)][string]$ArchivePath
)
$ErrorActionPreference = 'Stop'
if ($Rid -ne [Runtime.InteropServices.RuntimeInformation]::RuntimeIdentifier) { throw "Stage the SDK on its target RID: $Rid" }
$root = Split-Path -Parent $PSScriptRoot
$build = (Resolve-Path -LiteralPath $BuildDirectory).Path
$stage = Join-Path $build ('testing-install-' + [guid]::NewGuid().ToString('N'))
$archive = [IO.Path]::GetFullPath($ArchivePath)
$native = (Resolve-Path -LiteralPath $NativeDirectory).Path
$manifest = Get-Content -LiteralPath (Join-Path $native 'gua-build-manifest.json') -Raw | ConvertFrom-Json
$probe = Join-Path $root 'tools/Gua.ArtifactProbe/bin/Release/net10.0/Gua.ArtifactProbe.dll'
if (!(Test-Path -LiteralPath $probe)) { throw 'Stage the matching development native assets first.' }
if ($manifest.build.flavor -ne 'development' -or !$manifest.build.remoteEnabled -or $manifest.build.configuration -ne 'Release') {
    throw 'The distributable Testing SDK requires the remote-enabled development Release build.'
}
cmake --install $build --config Release --component Testing --prefix $stage
if ($LASTEXITCODE) { throw 'Failed to install GuaTesting.' }
$bin = Join-Path $stage $(if ($IsWindows) { 'bin' } else { 'lib' })
$core = if ($IsWindows) { 'gua.dll' } elseif ($IsMacOS) { 'libgua.dylib' } else { 'libgua.so' }
$testing = $core.Replace('gua.', 'gua_testing.')
$originalPath = $env:PATH
try {
    if ($IsWindows) { $env:PATH = "$bin;$env:PATH" }
    foreach ($file in $core, $testing) {
        $symbol = if ($file -eq $core) { 'gua_copy_build_info_json' } else { 'gua_testing_copy_build_info_json' }
        $identity = (& dotnet $probe native (Join-Path $bin $file) $symbol) | ConvertFrom-Json
        if ($LASTEXITCODE -or ($identity | ConvertTo-Json -Depth 10 -Compress) -cne ($manifest.build | ConvertTo-Json -Depth 10 -Compress)) {
            throw "Testing SDK and runtime come from different builds: $file"
        }
    }
} finally { $env:PATH = $originalPath }
# Use the exact bytes distributed in Gua.Core. Unix install can rewrite RPATH.
Copy-Item -LiteralPath (Join-Path $native $core) -Destination $bin -Force
if (!(Test-Path -LiteralPath (Join-Path $stage 'licenses/LodePNG.txt'))) { throw 'Enable GUA_TESTING_PNG for release archives.' }
$files = @(Get-ChildItem -LiteralPath $stage -Recurse -File | Sort-Object FullName | ForEach-Object {
    [ordered]@{ path = [IO.Path]::GetRelativePath($stage, $_.FullName).Replace('\', '/')
        sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() }
})
[ordered]@{ schemaVersion = 1; abiVersion = 1; rid = $Rid; build = $manifest.build; files = $files } |
    ConvertTo-Json -Depth 12 | Set-Content -LiteralPath (Join-Path $stage 'gua-testing-build-manifest.json') -Encoding utf8NoBOM
New-Item -ItemType Directory -Force (Split-Path -Parent $archive) | Out-Null
[IO.Compression.ZipFile]::CreateFromDirectory($stage, $archive)
Write-Host "Created $archive"
