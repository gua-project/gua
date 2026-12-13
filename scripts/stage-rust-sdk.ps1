param(
    [Parameter(Mandatory)][string]$BuildDirectory,
    [Parameter(Mandatory)][string]$NativeDirectory,
    [Parameter(Mandatory)][string]$ArchivePath
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$rid = [Runtime.InteropServices.RuntimeInformation]::RuntimeIdentifier
if ($rid -notin 'win-x64','linux-x64','osx-x64','osx-arm64') { throw "Unsupported target: $rid" }
$build = (Resolve-Path -LiteralPath $BuildDirectory).Path
$source = (Resolve-Path -LiteralPath $NativeDirectory).Path
$archive = [IO.Path]::GetFullPath($ArchivePath)
$work = Join-Path $build ('rust-' + [guid]::NewGuid().ToString('N'))
$crate = Join-Path $work 'sdk'
$native = Join-Path $crate 'native'
$install = Join-Path $work 'testing'
$probe = Join-Path $root 'tools/Gua.ArtifactProbe/bin/Release/net10.0/Gua.ArtifactProbe.dll'
$identity = (Get-Content -Raw -LiteralPath (Join-Path $source 'gua-build-manifest.json') | ConvertFrom-Json).build
if ($identity.flavor -ne 'development' -or !$identity.remoteEnabled -or $identity.configuration -ne 'Release') {
    throw 'The desktop Rust SDK requires the remote-enabled development Release build.'
}
$version = (Select-String -LiteralPath (Join-Path $build 'CMakeCache.txt') -Pattern '^GUA_VERSION:STRING=(.+)$').Matches.Groups[1].Value
if ($version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$') { throw 'Invalid Gua version.' }
New-Item -ItemType Directory -Path $native -Force | Out-Null
cmake --install $build --config Release --component Testing --prefix $install
if ($LASTEXITCODE) { throw 'Failed to install the shared Testing SDK.' }
$bin = Join-Path $install $(if ($IsWindows) { 'bin' } else { 'lib' })
$core = if ($IsWindows) { 'gua.dll' } elseif ($IsMacOS) { 'libgua.dylib' } else { 'libgua.so' }
$runtime = $core.Replace('gua.', 'gua_runtime.')
$testing = $core.Replace('gua.', 'gua_testing.')
foreach ($name in $core, $runtime) { Copy-Item -LiteralPath (Join-Path $source $name) -Destination $native }
Copy-Item -LiteralPath (Join-Path $bin $testing) -Destination $native
Copy-Item -LiteralPath (Join-Path $install 'licenses/LodePNG.txt') -Destination $crate
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination $crate
if ($IsWindows) {
    foreach ($name in 'gua.lib', 'gua_testing.lib') {
        Copy-Item -LiteralPath (Join-Path $install "lib/$name") -Destination $native
    }
    Copy-Item -LiteralPath (Join-Path $build 'native/gua-runtime/Release/gua_runtime.lib') -Destination $native
}
$previousPath = $env:PATH
try {
    if ($IsWindows) { $env:PATH = "$native;$env:PATH" }
    foreach ($item in @(@($core,'gua'), @($runtime,'gua_runtime'), @($testing,'gua_testing'))) {
        $info = (& dotnet $probe native (Join-Path $native $item[0]) "$($item[1])_copy_build_info_json") | ConvertFrom-Json
        if ($LASTEXITCODE -or ($info | ConvertTo-Json -Depth 10 -Compress) -cne ($identity | ConvertTo-Json -Depth 10 -Compress)) {
            throw "Rust SDK binary from a different build: $($item[0])"
        }
    }
} finally { $env:PATH = $previousPath }

$rust = Join-Path $root 'bindings/rust'
$viewer = Join-Path $root 'artifacts/trace-viewer'
$viewerMetadata = Get-Content -Raw -LiteralPath (Join-Path $viewer 'version.json') | ConvertFrom-Json
$scriptHash = [Security.Cryptography.SHA256]::HashData([IO.File]::ReadAllBytes((Join-Path $viewer 'viewer.js')))
if ($viewerMetadata.sourceCommit -cne $identity.sourceCommit -or
    [Convert]::ToBase64String($scriptHash) -cne $viewerMetadata.scriptSha256) {
    throw 'Rebuild the Trace viewer from the same commit as the native SDK.'
}
Copy-Item -LiteralPath (Join-Path $viewer 'viewer.js') -Destination $native
Copy-Item -LiteralPath (Join-Path $viewer 'Viewer.LICENSES.txt') -Destination $crate
Copy-Item -LiteralPath (Join-Path $viewer 'version.json') -Destination (Join-Path $crate 'viewer-version.json')
Copy-Item -LiteralPath (Join-Path $root 'protocol/schema') -Destination (Join-Path $crate 'schemas') -Recurse
cargo run --locked --manifest-path (Join-Path $rust 'codegen/Cargo.toml') -- (Join-Path $native 'bindings.rs')
if ($LASTEXITCODE) { throw 'Could not generate target-specific Rust bindings.' }
$files = [ordered]@{}
foreach ($file in (Get-ChildItem -LiteralPath $native -File | Sort-Object Name)) {
    $files[$file.Name] = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
}
$resources = [ordered]@{}
foreach ($name in 'LICENSE','Viewer.LICENSES.txt','viewer-version.json') {
    $resources[$name] = (Get-FileHash -LiteralPath (Join-Path $crate $name)).Hash.ToLowerInvariant()
}
foreach ($file in (Get-ChildItem -LiteralPath (Join-Path $crate 'schemas') -File | Sort-Object Name)) {
    $resources["schemas/$($file.Name)"] = (Get-FileHash -LiteralPath $file.FullName).Hash.ToLowerInvariant()
}
[ordered]@{ schemaVersion = 1; abiVersion = 1; rid = $rid; version = $version; build = $identity; files = $files; resources = $resources } |
    ConvertTo-Json -Depth 12 | Set-Content -LiteralPath (Join-Path $native 'sdk.json') -Encoding utf8NoBOM
foreach ($name in 'src','examples','build.rs','README.md') {
    Copy-Item -LiteralPath (Join-Path $rust $name) -Destination $crate -Recurse
}
foreach ($name in 'Cargo.toml','Cargo.lock') {
    $contents = (Get-Content -LiteralPath (Join-Path $rust $name) -Raw).Replace('version = "0.0.0-ci"', "version = `"$version`"")
    Set-Content -LiteralPath (Join-Path $crate $name) -Value $contents -NoNewline -Encoding utf8NoBOM
}
New-Item -ItemType Directory -Force (Split-Path -Parent $archive) | Out-Null
[IO.Compression.ZipFile]::CreateFromDirectory($crate, $archive)
Write-Host "Created $archive"
