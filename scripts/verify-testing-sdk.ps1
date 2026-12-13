param(
    [Parameter(Mandatory)][string]$SdkRoot,
    [Parameter(Mandatory)][string]$NativeAssetsRoot,
    [string]$ArchiveDirectory,
    [string]$Version
)
$ErrorActionPreference = 'Stop'
$ridNames = @('win-x64','linux-x64','osx-x64','osx-arm64')
$nativeRids = @(Get-ChildItem -LiteralPath $NativeAssetsRoot -Directory | ForEach-Object Name)
if (!$nativeRids.Count -or @($nativeRids | Where-Object { $_ -cnotin $ridNames }).Count) { throw 'Expected desktop RID directories.' }
$common = $null
$license = $null
foreach ($rid in $nativeRids) {
    $sdk = [IO.Path]::GetFullPath((Join-Path $SdkRoot $rid))
    if ($ArchiveDirectory) {
        if (!$Version -or (Test-Path -LiteralPath $sdk)) { throw 'Extract the versioned SDK into an empty directory.' }
        $archives = @(Get-ChildItem -LiteralPath $ArchiveDirectory -Recurse -File |
            Where-Object Name -CEQ "gua-testing-$rid-v$Version.zip")
        if ($archives.Count -ne 1) { throw "Expected exactly one Testing SDK archive for $rid." }
        [IO.Compression.ZipFile]::ExtractToDirectory($archives[0].FullName, $sdk)
    }
    $native = Join-Path $NativeAssetsRoot $rid
    $expected = Get-Content -LiteralPath (Join-Path $native 'gua-build-manifest.json') -Raw | ConvertFrom-Json
    $manifest = Get-Content -LiteralPath (Join-Path $sdk 'gua-testing-build-manifest.json') -Raw | ConvertFrom-Json
    $identity = $manifest.build | ConvertTo-Json -Depth 10 -Compress
    if ($manifest.schemaVersion -ne 1 -or $manifest.abiVersion -ne 1 -or $manifest.rid -cne $rid -or
        $manifest.build.flavor -ne 'development' -or $manifest.build.configuration -ne 'Release' -or !$manifest.build.remoteEnabled -or
        $manifest.build.sourceCommit -cnotmatch '^[0-9a-f]{40}$' -or !$manifest.build.buildId -or
        $identity -cne ($expected.build | ConvertTo-Json -Depth 10 -Compress) -or ($common -and $common -cne $identity)) {
        throw "Incompatible Testing SDK build or ABI: $rid"
    }
    $common = $identity
    $core = if ($rid -eq 'win-x64') { 'bin/gua.dll' } elseif ($rid -eq 'linux-x64') { 'lib/libgua.so' } else { 'lib/libgua.dylib' }
    $files = @(Get-ChildItem -LiteralPath $sdk -Recurse -Force -File | Where-Object Name -CNE 'gua-testing-build-manifest.json')
    if ($files.Count -ne @($manifest.files).Count) { throw "Incomplete Testing SDK manifest: $rid" }
    foreach ($file in $files) {
        $path = [IO.Path]::GetRelativePath($sdk, $file.FullName).Replace('\', '/')
        $entry = @($manifest.files | Where-Object path -CEQ $path)
        if ($entry.Count -ne 1 -or $entry[0].sha256 -cne (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()) {
            throw "Testing SDK hash mismatch: $rid/$path"
        }
    }
    foreach ($required in $core, $core.Replace('gua.', 'gua_testing.'), 'include/gua/testing.h', 'include/gua/testing_client.hpp',
        'include/gua/testing_trace.hpp', 'include/gua/testing_artifacts.hpp', 'lib/cmake/GuaTesting/GuaTestingConfig.cmake',
        'LICENSE', 'licenses/LodePNG.txt', 'testing-abi-v1.md', 'schema/testing-command-v1.schema.json', 'schema/selector.schema.json') {
        if ($manifest.files.path -cnotcontains $required) { throw "Testing SDK lacks $required for $rid" }
    }
    $coreHash = (Get-FileHash -LiteralPath (Join-Path $native ([IO.Path]::GetFileName($core)))).Hash
    if ((Get-FileHash -LiteralPath (Join-Path $sdk $core)).Hash -ne $coreHash) { throw "SDK Core differs from Gua.Core: $rid" }
    $notice = (Get-FileHash -LiteralPath (Join-Path $sdk 'licenses/LodePNG.txt')).Hash
    if ($license -and $license -ne $notice) { throw 'Testing SDK third-party notices disagree.' }
    $license = $notice
}
if (@(Get-ChildItem -LiteralPath $SdkRoot -Directory | Where-Object { $_.Name -cnotin $nativeRids }).Count) {
    throw 'Unexpected extra Testing SDK directories.'
}
Write-Host "Verified Testing SDK ABI 1 for $($nativeRids -join ', ')."
