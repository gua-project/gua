$ErrorActionPreference = 'Stop'
$helpers = Join-Path $PSScriptRoot '../.github/scripts'
$feed = New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) "gua-feed-$([guid]::NewGuid())")
function Assert-Rejected([scriptblock]$Action, [string]$Message) {
    try { & $Action } catch {
        if ($_.Exception.Message -notlike $Message) { throw }
        return
    }
    throw "Expected rejection: $Message"
}
$verify = { & "$helpers/verify-release-packages.ps1" -Directory $feed.FullName -Version 1.2.3 }
Assert-Rejected $verify 'Expected exactly*'
foreach ($id in 'Core','Runtime','Testing','Testing.Godot','Testing.Unity','Testing.Recording','Testing.Snapshots','Testing.Visual') {
    New-Item -ItemType File -Path "$feed/Gua.$id.1.2.3.nupkg" | Out-Null
}
Assert-Rejected $verify 'Expected exactly*'
New-Item -ItemType File -Path "$feed/Gua.Testing.Stride.1.2.3.nupkg" | Out-Null
Assert-Rejected $verify 'Expected exactly*'
New-Item -ItemType File -Path "$feed/Gua.Stride.1.2.3.nupkg" | Out-Null
& $verify
Rename-Item "$feed/Gua.Core.1.2.3.nupkg" 'Gua.Core.1.2.2.nupkg'
Assert-Rejected $verify 'Expected exactly*'

# Exercise the actual polling loop with no network or sleep.
function Invoke-RestMethod($Uri, $TimeoutSec) {
    if ($Uri -cne 'https://api.nuget.org/v3-flatcontainer/gua.runtime/index.json') { throw 'Unexpected index' }
    $counts.queries++
    if ($counts.queries -eq 1) { throw 'Transient registry failure' }
    @{ versions = @('1.2.2') }
}
function Start-Sleep($Seconds) { $counts.waits++ }
$counts = @{ queries = 0; waits = 0 }
& "$helpers/wait-nuget-version.ps1" -Package Gua.Runtime -Version 1.2.2
if ($counts.queries -ne 2 -or $counts.waits -ne 1) { throw 'Did not recover from registry failure.' }
$counts = @{ queries = 0; waits = 0 }
Assert-Rejected { & "$helpers/wait-nuget-version.ps1" -Package Gua.Runtime -Version 1.2.3 } 'Gua.Runtime 1.2.3 was not indexed*'
if ($counts.queries -ne 60 -or $counts.waits -ne 59) { throw 'Wrong retry limit.' }

$trx = "$feed/smoke.trx"
$checkSmoke = { & "$helpers/verify-unity-smoke.ps1" -Results $trx -TestName 'Fixture' }
$passed = '<UnitTestResult testName="Fixture" outcome="Passed"/>'
foreach ($result in '', ($passed + $passed), $passed.Replace('Passed','NotExecuted'), $passed.Replace('Fixture','Other'), $passed) {
    "<TestRun><Results>$result</Results></TestRun>" | Set-Content $trx
    if ($result -ceq $passed) { & $checkSmoke }
    else { Assert-Rejected $checkSmoke 'Expected one passing Unity smoke test*' }
}
Write-Host 'Release publication guards passed.'
