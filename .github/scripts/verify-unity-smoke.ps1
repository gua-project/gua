param(
    [Parameter(Mandatory)][string]$Results,
    [Parameter(Mandatory)][string]$TestName
)
$ErrorActionPreference = 'Stop'
[xml]$report = Get-Content -LiteralPath $Results -Raw
$cases = @($report.SelectNodes("/*[local-name()='TestRun']/*[local-name()='Results']/*[local-name()='UnitTestResult']"))
if ($cases.Count -ne 1 -or $cases[0].testName -cne $TestName -or $cases[0].outcome -cne 'Passed') {
    throw "Expected one passing Unity smoke test '$TestName'. See $Results."
}
