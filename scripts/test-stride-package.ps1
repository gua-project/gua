param(
    [Parameter(Mandatory)][string]$PackageDirectory,
    [string]$Version = '0.0.0-ci',
    [string]$OutputDirectory = 'artifacts/stride-tests',
    [string]$SamplePath
)
$ErrorActionPreference = 'Stop'
if ([Runtime.InteropServices.RuntimeInformation]::RuntimeIdentifier -ne 'win-x64') {
    throw 'Run the Stride process tests on Windows x64 with PowerShell 7.'
}
$source = (Resolve-Path -LiteralPath $PackageDirectory).Path
$output = [IO.Path]::GetFullPath($OutputDirectory)

function Invoke-StrideTests([string]$Suite) {
    $report = "$Suite.trx"
    $results = Join-Path $work 'results'
    dotnet test $project $property -c Release --no-restore --filter "FullyQualifiedName~.$Suite." --results-directory $results --logger "trx;LogFileName=$report"
    $status = $LASTEXITCODE
    $path = Join-Path $results $report
    if (Test-Path -LiteralPath $path) { Copy-Item -LiteralPath $path -Destination $output }
    if ($status) { throw "$Suite failed." }
    [xml]$trx = Get-Content -LiteralPath $path -Raw
    $cases = @($trx.TestRun.Results.UnitTestResult)
    if (!$cases.Count -or @($cases | Where-Object outcome -CNE 'Passed').Count) {
        throw "Missing or skipped $Suite results."
    }
    if ($Suite -eq 'CounterTests' -and ($cases.Count -ne 1 -or $cases[0].testName -cne 'IncrementUpdatesOnlyTheSelectedGame')) {
        throw 'Missing Stride desktop counter result.'
    }
}

$previous = @{}
foreach ($variable in 'GUA_NATIVE_DIR','GUA_RUNTIME_NATIVE_DIR','GUA_TESTING_NATIVE_DIR','GUA_STRIDE_FIXTURE','GUA_STRIDE_SAMPLE','GUA_STRIDE_SAMPLE_NATIVE') {
    $previous[$variable] = [Environment]::GetEnvironmentVariable($variable)
}
$work = [IO.Directory]::CreateTempSubdirectory('gua-stride-').FullName
try {
    $feed = Join-Path $work 'feed'
    New-Item -ItemType Directory -Force $output, $feed | Out-Null
    foreach ($id in 'Gua.Core','Gua.Testing','Gua.Testing.Stride','Gua.Runtime','Gua.Stride') {
        Copy-Item -LiteralPath (Join-Path $source "$id.$Version.nupkg") -Destination $feed
    }
    $fixture = 'Gua.Stride.TestGame'
    $tests = 'Gua.Testing.Stride.Tests'
    foreach ($name in $fixture, $tests) {
        $directory = Join-Path $PSScriptRoot "../bindings/dotnet/tests/$name"
        $target = New-Item -ItemType Directory (Join-Path $work $name)
        Copy-Item "$directory/*.cs", "$directory/*.csproj" -Destination $target
    }
    $project = Join-Path $work "$tests/$tests.csproj"
    $game = Join-Path $work "$fixture/$fixture.csproj"
    $property = "-p:GuaPackageVersion=$Version"

    # Seed only third-party dependencies online. The actual restore runs with
    # empty caches and the local candidate files, outside Directory.Build.props.
    $config = Join-Path $work 'seed.config'
    $escaped = [Security.SecurityElement]::Escape($feed)
    @"
<configuration>
  <packageSources><clear/><add key="local" value="$escaped"/><add key="nuget" value="https://api.nuget.org/v3/index.json"/></packageSources>
  <packageSourceMapping>
    <packageSource key="local"><package pattern="Gua.*"/></packageSource>
    <packageSource key="nuget"><package pattern="*"/></packageSource>
  </packageSourceMapping>
</configuration>
"@ | Set-Content -LiteralPath $config -Encoding utf8NoBOM
    $seed = Join-Path $work 'seed'
    $adapter = New-Item -ItemType Directory (Join-Path $work 'AdapterConsumer')
    $consumer = Join-Path $adapter 'AdapterConsumer.csproj'
    @"
<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0-windows</TargetFramework></PropertyGroup>
  <ItemGroup><PackageReference Include="Gua.Stride" Version="[$Version]" /></ItemGroup>
</Project>
"@ | Set-Content $consumer
    @"
using var adapter = new Gua.Stride.StrideUiAdapter();
System.Action<Stride.Engine.Game, string> afterDraw = adapter.AfterDraw;
System.Console.WriteLine(adapter.Runtime.GetType().FullName);
"@ | Set-Content "$adapter/Program.cs"
    foreach ($item in $project, $consumer) {
        dotnet restore $item $property --configfile $config --packages $seed
        if ($LASTEXITCODE) { throw "Failed to acquire dependencies for $item" }
    }
    Get-ChildItem -LiteralPath $seed -Filter '*.nupkg' -Recurse -File |
        Where-Object Name -NotLike 'Gua.*' | Copy-Item -Destination $feed

    foreach ($item in $game, $project, $consumer) {
        dotnet restore $item $property --source $feed --packages "$work/packages" --no-http-cache -p:NuGetAudit=false
        if ($LASTEXITCODE) { throw "Local package restore failed for $item" }
    }
    $assetsPath = Join-Path $work "$tests/obj/project.assets.json"
    Copy-Item -LiteralPath $assetsPath -Destination $output
    $assets = Get-Content -LiteralPath $assetsPath -Raw | ConvertFrom-Json -AsHashtable
    $expected = @("Gua.Core/$Version", "Gua.Testing/$Version", "Gua.Testing.Stride/$Version")
    $actual = @($assets.libraries.Keys | Where-Object { $_ -like 'Gua.*' -or $_ -like 'Stride.*' -or $assets.libraries[$_].type -eq 'project' })
    if ($actual.Count -ne $expected.Count -or (Compare-Object $expected $actual -CaseSensitive)) {
        throw "Unexpected engine, project or Gua dependency in the external test project: $actual"
    }
    dotnet build $game $property -c Release --no-restore -o "$work/game"
    if ($LASTEXITCODE) { throw 'Failed to build the headless process fixture.' }

    $env:GUA_NATIVE_DIR = $null
    $env:GUA_RUNTIME_NATIVE_DIR = $null
    $env:GUA_TESTING_NATIVE_DIR = $null
    dotnet run --project $consumer -c Release --no-restore
    if ($LASTEXITCODE) { throw 'Failed to load the packaged Stride adapter and runtime.' }
    $env:GUA_STRIDE_FIXTURE = Join-Path $work "game/$fixture.exe"
    Invoke-StrideTests 'HostTests'
    Invoke-StrideTests 'BridgeTests'
    if ($SamplePath) {
        $env:GUA_STRIDE_SAMPLE = (Resolve-Path -LiteralPath $SamplePath).Path
        $env:GUA_STRIDE_SAMPLE_NATIVE = Join-Path $work 'game/runtimes/win-x64/native'
        Invoke-StrideTests 'CounterTests'
    }
} finally {
    foreach ($variable in $previous.Keys) { [Environment]::SetEnvironmentVariable($variable, $previous[$variable]) }
    $temp = [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath())
    $resolved = (Resolve-Path -LiteralPath $work).Path
    if ((Split-Path -Parent $resolved) -eq $temp -and (Split-Path -Leaf $resolved) -like 'gua-stride-*' -and $resolved -eq $work) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
