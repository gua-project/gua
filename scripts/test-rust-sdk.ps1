param(
    [Parameter(Mandatory)][string]$ArchivePath,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][ValidateSet('win-x64','linux-x64','osx-x64','osx-arm64')][string]$Rid,
    [Parameter(Mandatory)][string]$HostFile,
    [Parameter(Mandatory)][string]$ManagedConsumer,
    [string]$Python = $(if ($IsWindows) { 'python' } else { 'python3' })
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$archive = (Resolve-Path -LiteralPath $ArchivePath).Path
$managed = (Resolve-Path -LiteralPath $ManagedConsumer).Path
$server = (Resolve-Path -LiteralPath $HostFile).Path
if ($Rid -cne [Runtime.InteropServices.RuntimeInformation]::RuntimeIdentifier) { throw "Run the consumer on $Rid." }

function Invoke-RustSdkCheck([string]$Tool, [string[]]$Arguments) {
    & $Tool @Arguments
    if ($LASTEXITCODE) { throw "$Tool failed with exit code $LASTEXITCODE" }
}

function Test-RustSdkRejection([string]$Manifest, [string]$Field, [string]$Diagnostic) {
    # Only mutate the consumer's private extraction. An unrelated build failure isn't evidence.
    $original = [IO.File]::ReadAllBytes($Manifest)
    $PSNativeCommandUseErrorActionPreference = $false
    try {
        $copy = [Text.Encoding]::UTF8.GetString($original) | ConvertFrom-Json -AsHashtable
        if ($Field -eq 'bindings.rs') { $copy.files[$Field] = '0' * 64 }
        else { $copy[$Field] = 'incorrect' }
        [IO.File]::WriteAllText($Manifest, ($copy | ConvertTo-Json -Depth 10))
        $output = & cargo build --release --locked --manifest-path bindings/rust/Cargo.toml --example game 2>&1
        if (!$LASTEXITCODE -or !(($output | Out-String).Contains($Diagnostic))) {
            throw "Expected rejection of $Field with '$Diagnostic'. Got $output"
        }
        Write-Host "Verified rejection of $Field ($Diagnostic)."
    } finally { [IO.File]::WriteAllBytes($Manifest, $original) }
}

$variables = @('GUA_NATIVE_DIR','GUA_TESTING_NATIVE_DIR','GUA_RUNTIME_NATIVE_DIR','GUA_RUST_SDK',
    'GUA_UPDATE_BASELINES','GUA_UPDATE_SEMANTIC_BASELINES','CARGO_TARGET_DIR','CARGO_ENCODED_RUSTFLAGS','RUSTFLAGS')
$before = @{}
foreach ($name in $variables) { $before[$name] = [Environment]::GetEnvironmentVariable($name) }
$temporary = [IO.Directory]::CreateTempSubdirectory('gua-rust-consumer-').FullName
try {
    $work = $temporary
    if (!$IsWindows) {
        $work = & $Python -I -c 'import pathlib, sys; print(pathlib.Path(sys.argv[1]).resolve(strict=True))' $temporary
        if ($LASTEXITCODE -or ![IO.Path]::IsPathFullyQualified($work)) { throw 'Cannot resolve the consumer directory.' }
    }
    foreach ($name in $variables) { [Environment]::SetEnvironmentVariable($name,$null) }
    # Build in a fresh tree with just the downloaded crate and the external application.
    # No Gua checkout paths, loader overrides, binding generator or Clang are needed.
    $sdk = Join-Path $work 'bindings/rust'
    $app = Join-Path $work 'tests/rust-consumer'
    $data = Join-Path $work 'exchange'
    $gameBin = Join-Path $work 'game'
    $testBin = Join-Path $work 'tester'
    New-Item -ItemType Directory -Path $app,$data,$gameBin,$testBin | Out-Null
    [IO.Compression.ZipFile]::ExtractToDirectory($archive, $sdk)
    $native = Join-Path $sdk 'native'
    $identity = Get-Content -LiteralPath (Join-Path $native 'sdk.json') -Raw | ConvertFrom-Json
    if ($identity.version -cne $Version -or $identity.rid -cne $Rid -or $identity.abiVersion -ne 1 -or
        $identity.build.flavor -cne 'development' -or !$identity.build.remoteEnabled -or
        $identity.build.configuration -cne 'Release' -or $identity.build.sourceCommit -cnotmatch '^[a-f0-9]{40}$') {
        throw 'Wrong Rust archive identity.'
    }
    if ($env:GITHUB_SHA -and $identity.build.sourceCommit -cne $env:GITHUB_SHA) { throw 'Wrong Rust SDK commit.' }
    foreach ($required in 'LICENSE','LodePNG.txt','Viewer.LICENSES.txt','viewer-version.json','schemas/testing-command-v1.schema.json') {
        if (!(Test-Path -LiteralPath (Join-Path $sdk $required) -PathType Leaf)) { throw "Missing $required" }
    }
    $core = if ($IsWindows) { 'gua.dll' } elseif ($IsMacOS) { 'libgua.dylib' } else { 'libgua.so' }
    $runtime = $core.Replace('gua.', 'gua_runtime.')
    $testing = $core.Replace('gua.', 'gua_testing.')
    $managedAssets = Join-Path (Split-Path -Parent $managed) "runtimes/$Rid/native"
    foreach ($library in $core,$runtime,$testing) {
        $file = Join-Path $native $library
        if ((Get-FileHash -LiteralPath $file).Hash -cne (Get-FileHash -LiteralPath (Join-Path $managedAssets $library)).Hash) {
            throw "Rust SDK and managed packages supplied different $library files."
        }
        Copy-Item -LiteralPath $file -Destination $testBin
        if ($library -ne $testing) { Copy-Item -LiteralPath $file -Destination $gameBin }
    }

    $source = Join-Path $root 'tests/rust-consumer'
    foreach ($name in 'Cargo.toml','src','game.py') {
        Copy-Item -LiteralPath (Join-Path $source $name) -Destination $app -Recurse
    }
    $lock = (Get-Content -LiteralPath (Join-Path $source 'Cargo.lock') -Raw).Replace('version = "0.0.0-ci"', "version = `"$Version`"")
    Set-Content -LiteralPath (Join-Path $app 'Cargo.lock') -Value $lock -NoNewline -Encoding utf8NoBOM
    $env:CARGO_TARGET_DIR = Join-Path $work 'target'
    if ($IsLinux) { $env:CARGO_ENCODED_RUSTFLAGS = '-Clink-arg=-Wl,-rpath,$ORIGIN' }
    if ($IsMacOS) { $env:CARGO_ENCODED_RUSTFLAGS = '-Clink-arg=-Wl,-rpath,@executable_path' }
    $suffix = if ($IsWindows) { '.exe' } else { '' }
    $release = Join-Path $env:CARGO_TARGET_DIR 'release'
    $game = Join-Path $gameBin "game$suffix"
    $tester = Join-Path $testBin "test$suffix"
    $consumer = Join-Path $testBin "rust-consumer$suffix"
    $fixture = Join-Path $root 'protocol/fixtures/testing-v1.json'
    Copy-Item -LiteralPath $fixture -Destination $data
    Copy-Item -LiteralPath (Join-Path $root 'protocol/fixtures/timed-testing-v1.json') -Destination $data
    [IO.File]::WriteAllBytes((Join-Path $data 'frame.png'), [byte[]](Get-Content -LiteralPath $fixture -Raw | ConvertFrom-Json).png)

    Push-Location $work
    try {
        Invoke-RustSdkCheck cargo @('build','--release','--locked','--manifest-path','bindings/rust/Cargo.toml','--example','game')
        Copy-Item -LiteralPath (Join-Path $release "examples/game$suffix") -Destination $game
        Invoke-RustSdkCheck cargo @('build','--release','--locked','--manifest-path','bindings/rust/Cargo.toml','--features','testing','--example','test')
        Copy-Item -LiteralPath (Join-Path $release "examples/test$suffix") -Destination $tester
        Invoke-RustSdkCheck cargo @('build','--release','--locked','--manifest-path','tests/rust-consumer/Cargo.toml')
        Copy-Item -LiteralPath (Join-Path $release "rust-consumer$suffix") -Destination $consumer
        # The distributed crate's own tests must also be self-contained.
        Invoke-RustSdkCheck cargo @('test','--release','--locked','--manifest-path','bindings/rust/Cargo.toml','--all-features','--lib')
        Invoke-RustSdkCheck $consumer @('--launch',$game,(Get-FileHash -LiteralPath $game).Hash,$data)
        Invoke-RustSdkCheck $Python @('-B', (Join-Path $app 'game.py'), '--game', $game, '--tester', $tester, '--consumer', $consumer, '--managed', $managed)
        & (Join-Path $source 'network.ps1') -Python $Python -Client $consumer -Work $data
        Invoke-RustSdkCheck $Python @('-B', (Join-Path $root 'native/gua-testing/tests/remote.py'), '--host', $server, '--cwd', $app, $consumer)
        Invoke-RustSdkCheck $consumer @('--produce',$data)
        Invoke-RustSdkCheck $Python @('-B', (Join-Path $root 'native/gua-testing/tests/remote.py'), '--host', $server, '--cwd', $app, '--saved-v2', $data, 'dotnet', $managed)
        Invoke-RustSdkCheck dotnet @($managed,'--rust-artifacts',$data)
        Invoke-RustSdkCheck $consumer @('--consume',$data)
        $manifest = Join-Path $native 'sdk.json'
        Test-RustSdkRejection $manifest 'rid' 'wrong Gua Rust SDK target'
        Test-RustSdkRejection $manifest 'version' 'wrong Gua Rust SDK version'
        Test-RustSdkRejection $manifest 'bindings.rs' 'wrong SDK file: bindings.rs'
        Invoke-RustSdkCheck cargo @('build','--release','--locked','--manifest-path','bindings/rust/Cargo.toml','--example','game')
        Write-Host "Verified independent Rust consumer for $Version on $Rid at $($identity.build.sourceCommit)."
    } finally { Pop-Location }
} finally {
    foreach ($name in $variables) { [Environment]::SetEnvironmentVariable($name,$before[$name]) }
    $parent = [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath([IO.Path]::GetTempPath()))
    $resolved = (Resolve-Path -LiteralPath $temporary).Path
    if ((Split-Path -Parent $resolved) -eq $parent -and (Split-Path -Leaf $resolved) -like 'gua-rust-consumer-*') {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
