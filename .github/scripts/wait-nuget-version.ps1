param(
    [Parameter(Mandatory)][ValidateSet('Gua.Runtime','Gua.GameBuild','Gua.Core')][string]$Package,
    [Parameter(Mandatory)][string]$Version
)
$ErrorActionPreference = 'Stop'
$index = "https://api.nuget.org/v3-flatcontainer/$($Package.ToLowerInvariant())/index.json"
for ($attempt = 1; $attempt -le 60; $attempt++) {
    try {
        if ($Version -in (Invoke-RestMethod $index -TimeoutSec 15).versions) { return }
    } catch {
        Write-Warning "Cannot query $Package (attempt $attempt): $_"
    }
    if ($attempt -lt 60) { Start-Sleep -Seconds 30 }
}
throw "$Package $Version was not indexed after 60 attempts."
