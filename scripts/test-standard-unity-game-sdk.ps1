param([Parameter(Mandatory)][string]$Archive,[Parameter(Mandatory)][string]$UnityExecutable,[Parameter(Mandatory)][string]$OutputDirectory)
$ErrorActionPreference='Stop'
$root=Split-Path $PSScriptRoot
if(Test-Path $OutputDirectory){throw 'Use a new acceptance directory.'}
$fixture=(New-Item -Type Directory $OutputDirectory).FullName
New-Item -Type Directory "$fixture/Assets/Editor","$fixture/Packages","$fixture/ProjectSettings" | Out-Null
Copy-Item "$root/bindings/unity/Tests~/Fixtures/GuaVariantFixtureBuild.cs" "$fixture/Assets/Editor"
Copy-Item "$root/examples/unity-smoke/ProjectSettings/ProjectVersion.txt" "$fixture/ProjectSettings"
Copy-Item $Archive "$fixture/Packages/gua.tgz"
# The embedded-package smoke fixture may already have removed this dependency.
$manifest=Get-Content "$root/examples/unity-smoke/Packages/manifest.json" -Raw | ConvertFrom-Json -AsHashtable
$manifest['dependencies']['com.link1345.gua']='file:gua.tgz'
$manifest | ConvertTo-Json -Depth 100 | Set-Content "$fixture/Packages/manifest.json"
function Invoke-Editor($method,$log) {
    $process=Start-Process $UnityExecutable -ArgumentList @('-batchmode','-nographics','-quit','-projectPath',("`"$fixture`""),'-executeMethod',$method,'-logFile',("`"$fixture/$log.log`"")) -PassThru -WindowStyle Hidden
    if(!$process.WaitForExit(600000) -or $process.ExitCode -ne 0){throw "Unity failed: $log"}
}
foreach($tool in 'Gua.ProcessLoadProbe','Gua.EngineWireProbe'){
    dotnet build "$root/tools/$tool" -c Release --nologo -v quiet
    if($LASTEXITCODE){throw "Cannot build $tool"}
}
$observer="$root/tools/Gua.ProcessLoadProbe/bin/Release/net10.0/Gua.ProcessLoadProbe.dll"
$wire="$root/tools/Gua.EngineWireProbe/bin/Release/net10.0/Gua.EngineWireProbe.dll"
$beforeVariant=$env:GUA_BUILD_VARIANT
$beforePort=$env:GUA_BRIDGE_PORT
try {
$env:GUA_BRIDGE_PORT='19473'
foreach($mode in 'testing','off','player'){
    $method=@{testing='ConfigureTesting';off='ConfigureOff';player='ConfigurePlayer'}[$mode]
    Invoke-Editor "Gua.Unity.Editor.GuaGameBuildSetup.$method" "$mode-select"
    $settings=Get-Content "$fixture/Assets/GameSecurity/build-settings.json" -Raw|ConvertFrom-Json
    $source=Get-Content "$root/bindings/unity/Tests~/Fixtures/GameOwnedPolicyConsumer.cs" -Raw
    $source = $source.Replace('GameSecurity_fixture',"GameSecurity_$($settings.id)").Replace('GuaUnityRuntime.RunFrame();','// The SDK bootstrap drives the frame.')
    "#if GUA_VERIFIED_GAME_BUILD`n$source`n#endif" | Set-Content "$fixture/Assets/GameOwnedPolicyConsumer.cs"
    Invoke-Editor 'GuaVariantFixtureBuild.Run' "$mode-build"
    $player="$fixture/Player/Consumer.exe"
    $log="$fixture/$mode-game.log"
    $evidence="$fixture/$mode-native.json"
    $proc=Start-Process dotnet -ArgumentList @("`"$observer`"","`"$player`"","`"$evidence`"",'-batchmode','-nographics','-logFile',"`"$log`"") -PassThru -WindowStyle Hidden
    try {
        if($mode -ne 'off'){
            $deadline=[DateTime]::UtcNow.AddSeconds(45)
            while([DateTime]::UtcNow -lt $deadline -and !$proc.HasExited){
                if((Test-Path $log) -and (Get-Content $log -Raw) -match 'GAME_OWNED_UNITY_READY'){break}
                Start-Sleep -Milliseconds 200
            }
            dotnet $wire ws://127.0.0.1:19473 $mode
            if($LASTEXITCODE){throw "External action failed: $mode"}
        }
        if(!$proc.WaitForExit(45000) -or $proc.ExitCode -ne 0){throw "Observer failed: $mode"}
    } finally {if(!$proc.HasExited){$proc.Kill($true)}}
    $result=Get-Content $evidence -Raw|ConvertFrom-Json
    if($result.childExitCode -ne 0 -or @($result.guaNativeLoads).Count -ne 2 -or (Get-Content $log -Raw) -notmatch 'GAME_OWNED_UNITY_SUCCESS'){throw "Player failed: $mode"}
    if($mode -eq 'testing'){Copy-Item "$fixture/Player/Consumer_Data/Plugins/x86_64/gua.dll" "$fixture/testing.dll"}
    if($mode -eq 'off'){
        Copy-Item "$fixture/testing.dll" "$fixture/Player/Consumer_Data/Plugins/x86_64/gua.dll" -Force
        dotnet $observer $player "$fixture/swap-native.json" -batchmode -nographics -logFile "$fixture/swap-game.log"
        $result=Get-Content "$fixture/swap-native.json" -Raw|ConvertFrom-Json
        if($LASTEXITCODE -or $result.childExitCode -ne 78 -or @($result.guaNativeLoads).Count -ne 0){throw 'ON replacement was not refused before native load.'}
    }
}
Invoke-Editor 'Gua.Unity.Editor.GuaGameBuildSetup.ConfigureStandard' 'standard-select'
$env:GUA_BUILD_VARIANT='development'
Invoke-Editor 'GuaVariantFixtureBuild.Run' 'standard-build'
$plugins="$fixture/Player/Consumer_Data/Plugins"
if(Get-ChildItem $plugins -Recurse -Filter 'GameSecurity_*.dll'){throw 'Standard development Player still contains a verified-mode preloader.'}
} finally {
    $env:GUA_BUILD_VARIANT=$beforeVariant
    $env:GUA_BRIDGE_PORT=$beforePort
}
