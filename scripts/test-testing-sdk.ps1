param(
    [Parameter(Mandatory)][string]$ArchiveDirectory,
    [Parameter(Mandatory)][string]$PackageDirectory,
    [Parameter(Mandatory)][string]$Version,
    [Parameter(Mandatory)][ValidateSet('win-x64','linux-x64','osx-x64','osx-arm64')][string]$Rid,
    [string]$BuildDirectory,
    [switch]$IncludeRust,
    [string]$Python = $(if ($IsWindows) { 'python' } else { 'python3' })
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$feed = (Resolve-Path -LiteralPath $PackageDirectory).Path
$archives = @(Get-ChildItem -LiteralPath $ArchiveDirectory -Recurse -File | Where-Object Name -CEQ "gua-testing-$Rid-v$Version.zip")
if ($archives.Count -ne 1) { throw "Expected a unique Testing SDK archive for $Rid." }
if ($Rid -ne [Runtime.InteropServices.RuntimeInformation]::RuntimeIdentifier) { throw "Run the consumer on $Rid." }
function Run-Checked([string]$Tool, [string[]]$Arguments) {
    & $Tool @Arguments
    if ($LASTEXITCODE) { throw "$Tool failed with exit code $LASTEXITCODE" }
}
# Only the test server is built from the checkout. It is never on the client loader path.
if (!$BuildDirectory) {
    $BuildDirectory = Join-Path $root "build/testing-server-$Rid"
    Run-Checked cmake @('-S', $root, '-B', $BuildDirectory, '-DCMAKE_BUILD_TYPE=Release', '-DGUA_BUILD_GODOT=OFF',
        '-DGUA_BUILD_EXAMPLES=OFF', '-DGUA_DISTRIBUTION_FLAVOR=development', '-DGUA_ENABLE_REMOTE_AUTOMATION=ON')
    Run-Checked cmake @('--build', $BuildDirectory, '--config', 'Release', '--target', 'gua-testing-host', '--parallel', '4')
}
$build = (Resolve-Path -LiteralPath $BuildDirectory).Path
$hostDir = Join-Path $build 'native/gua-testing'
$runtimeDir = Join-Path $build 'native/gua-runtime'
$source = Join-Path $root 'tests/testing-consumer'
$runner = Join-Path $root 'native/gua-testing/tests/remote.py'
$fixture = Join-Path $root 'protocol/fixtures/testing-v1.json'
$temporary = [IO.Directory]::CreateTempSubdirectory('gua-testing-consumer-').FullName
$nativeName = if ($IsWindows) { 'gua_testing.dll' } elseif ($IsMacOS) { 'libgua_testing.dylib' } else { 'libgua_testing.so' }
$runtimeName = $nativeName.Replace('gua_testing', 'gua_runtime')
$suffix = if ($IsWindows) { '.exe' } else { '' }
$config = if ($IsWindows) { 'Release/' } else { '' }
$variables = @('GUA_NATIVE_DIR','GUA_TESTING_NATIVE_DIR','GUA_RUNTIME_NATIVE_DIR','GUA_UPDATE_BASELINES',
    'GUA_UPDATE_SEMANTIC_BASELINES','NUGET_PACKAGES','NUGET_HTTP_CACHE_PATH','DOTNET_CLI_HOME','PATH')
$before = @{}
foreach ($name in $variables) { $before[$name] = [Environment]::GetEnvironmentVariable($name) }
try {
    $work = $temporary
    if (!$IsWindows) {
        # macOS exposes its temp directory through /var -> /private/var. Resolve only
        # our empty workspace so the Trace reader still rejects links in the artifacts.
        $work = & $Python -I -c 'import pathlib, sys; print(pathlib.Path(sys.argv[1]).resolve(strict=True))' $temporary
        if ($LASTEXITCODE -or ![IO.Path]::IsPathFullyQualified($work)) { throw 'Cannot resolve the consumer directory.' }
    }
    $bin = Join-Path $work 'bin'
    $wrong = Join-Path $bin 'wrong'
    $server = Join-Path $work 'server'
    $data = Join-Path $work 'exchange'
    $sdk = Join-Path $work 'sdk'
    $cpp = Join-Path $work 'cpp'
    $cs = Join-Path $work 'cs'
    foreach ($name in $variables | Where-Object { $_ -like 'GUA_*' }) { [Environment]::SetEnvironmentVariable($name,$null) }
    [IO.Compression.ZipFile]::ExtractToDirectory($archives[0].FullName, $sdk)
    $native = Join-Path $sdk $(if ($IsWindows) { 'bin' } else { 'lib' })
    New-Item -ItemType Directory $cpp,$cs,$server,$data | Out-Null
    Copy-Item -LiteralPath (Join-Path $hostDir "$($config)gua-testing-host$suffix") -Destination $server
    Copy-Item -LiteralPath (Join-Path $runtimeDir "$config$runtimeName") -Destination $server
    $hostFile = Join-Path $server "gua-testing-host$suffix"
    $png = (Get-Content -LiteralPath $fixture -Raw | ConvertFrom-Json).png
    [IO.File]::WriteAllBytes((Join-Path $data 'frame.png'), [byte[]]$png)
    foreach ($file in 'CMakeLists.txt','consumer.cpp','incompatible.c','incompatible.cpp') {
        Copy-Item -LiteralPath (Join-Path $source $file) -Destination $cpp
    }
    foreach ($file in 'TestingConsumer.csproj','Program.cs') {
        Copy-Item -LiteralPath (Join-Path $source $file) -Destination $cs
    }
    if ((Get-Content -LiteralPath (Join-Path $cs 'TestingConsumer.csproj') -Raw) -match 'ProjectReference|HintPath|Compile.*Include') {
        throw 'The external .NET consumer must use package references only.'
    }
    Run-Checked cmake @('-S', $cpp, '-B', $bin, "-DCMAKE_PREFIX_PATH=$sdk", '-DCMAKE_BUILD_TYPE=Release')
    Run-Checked cmake @('--build', $bin, '--config', 'Release', '--parallel', '3')
    $app = Join-Path $bin "$($config)testing-consumer$suffix"
    $incompatible = if ($config) { Join-Path $wrong $config } else { $wrong }
    Run-Checked (Join-Path $incompatible "version-check$suffix") @()
    if ($IsWindows) { $env:PATH = "$native;$env:PATH" }
    Run-Checked $app @('--produce', $data)
    Run-Checked $Python @('-B', $runner, '--host', $hostFile, '--cwd', $cpp, $app)
    $env:PATH = $before['PATH']

    $env:NUGET_PACKAGES = Join-Path $work 'cache'
    $env:NUGET_HTTP_CACHE_PATH = Join-Path $work 'http-cache'
    $env:DOTNET_CLI_HOME = Join-Path $work 'dotnet'
    $project = Join-Path $cs 'TestingConsumer.csproj'
    $nuget = Join-Path $cs 'NuGet.Config'
    $escaped = [Security.SecurityElement]::Escape($feed)
    @"
<configuration>
  <packageSources><clear/><add key="local" value="$escaped"/><add key="nuget" value="https://api.nuget.org/v3/index.json"/></packageSources>
  <packageSourceMapping>
    <packageSource key="local"><package pattern="Gua.*"/></packageSource>
    <packageSource key="nuget"><package pattern="*"/></packageSource>
  </packageSourceMapping>
</configuration>
"@ | Set-Content -LiteralPath $nuget -Encoding utf8NoBOM
    Run-Checked dotnet @('restore', $project, "-p:TestingVersion=$Version", '-p:NuGetAudit=false', '--configfile', $nuget)
    Run-Checked dotnet @('build', $project, '-c', 'Release', '--no-restore', "-p:TestingVersion=$Version")
    $output = Join-Path $cs 'bin/Release/net10.0'
    $managed = Join-Path $output 'TestingConsumer.dll'
    $distributed = Join-Path $output "runtimes/$Rid/native/$nativeName"
    if ((Get-FileHash -LiteralPath $distributed).Hash -ne (Get-FileHash -LiteralPath (Join-Path $native $nativeName)).Hash) {
        throw 'The CMake SDK and the NuGet package supplied different Testing binaries.'
    }
    $env:GUA_TESTING_NATIVE_DIR = $incompatible
    Run-Checked dotnet @($managed, '--incompatible')
    $env:GUA_TESTING_NATIVE_DIR = $null
    Run-Checked dotnet @($managed, '--artifacts', $data)
    Run-Checked $Python @('-B', $runner, '--host', $hostFile, '--cwd', $cs, '--legacy-click', 'dotnet', $managed)
    if ($IsWindows) { $env:PATH = "$native;$env:PATH" }
    Run-Checked $app @('--consume', $data)
    if ($IncludeRust) {
        $env:PATH = $before['PATH']
        $rustArchives = @(Get-ChildItem -LiteralPath $ArchiveDirectory -Recurse -File | Where-Object Name -CEQ "gua-rust-$Rid-v$Version.zip")
        if ($rustArchives.Count -ne 1) { throw "Expected a unique Rust SDK archive for $Rid." }
        & (Join-Path $PSScriptRoot 'test-rust-sdk.ps1') -ArchivePath $rustArchives[0].FullName -Rid $Rid -Version $Version `
            -HostFile $hostFile -ManagedConsumer $managed -Python $Python
    }
    Write-Host "Verified independent Testing consumers for $Version on $Rid."
} finally {
    foreach ($name in $variables) { [Environment]::SetEnvironmentVariable($name,$before[$name]) }
    $parent = [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath([IO.Path]::GetTempPath()))
    if ((Split-Path -Parent $temporary) -eq $parent -and (Split-Path -Leaf $temporary) -like 'gua-testing-consumer-*') {
        Remove-Item -LiteralPath $temporary -Recurse -Force
    }
}
