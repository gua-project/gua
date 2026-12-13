param(
    [Parameter(Mandatory = $true)]
    [string]$PackageDirectory,

    [Parameter(Mandatory = $true)]
    [string]$Version
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.IO.Compression.FileSystem

function Assert-PackageEntries([string]$PackageName, [string[]]$ExpectedEntries) {
    $path = Join-Path $PackageDirectory "$PackageName.$Version.nupkg"
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "Native package is missing: $path"
    }

    $archive = [System.IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $path))
    try {
        $entries = @($archive.Entries | ForEach-Object { $_.FullName.Replace('\', '/') })
        foreach ($expected in $ExpectedEntries) {
            if ($entries -notcontains $expected) {
                throw "$PackageName is missing native package entry: $expected"
            }
            $component = $PackageName.Substring(4).ToLowerInvariant()
            $manifestName = $expected.Substring(0,$expected.LastIndexOf('/')+1) + "gua-$component-build-manifest.json"
            $manifestEntry = @($archive.Entries | Where-Object FullName -CEQ $manifestName)
            if ($manifestEntry.Count -ne 1) { throw "$PackageName lacks a unique compiled identity: $manifestName" }
            $reader = [IO.StreamReader]::new($manifestEntry[0].Open())
            try { $manifest = $reader.ReadToEnd() | ConvertFrom-Json } finally { $reader.Dispose() }
            $identity = $manifest.build | ConvertTo-Json -Depth 12 -Compress
            if ($script:PackageBuildIdentity -and $script:PackageBuildIdentity -ne $identity) { throw 'NuGet native components have different compiled identities.' }
            $script:PackageBuildIdentity = $identity
            $nativeEntry = @($archive.Entries | Where-Object FullName -CEQ $expected)
            $asset = [IO.Path]::GetFileName($expected)
            if ($component -eq 'testing') {
                $rid = $expected.Split('/')[1]
                if ($manifest.rid -cne $rid -or $manifest.abiVersion -ne 1 -or $manifest.schemaVersion -ne 1) { throw "Wrong Testing ABI or RID: $rid" }
                $asset = if ($rid -eq 'win-x64') { "bin/$asset" } else { "lib/$asset" }
                $notice = $archive.GetEntry('THIRD-PARTY-NOTICES.txt')
                $noticeHash = @($manifest.files | Where-Object path -CEQ 'licenses/LodePNG.txt')
                if (!$notice -or $noticeHash.Count -ne 1) { throw 'Missing LodePNG notice.' }
                $stream = $notice.Open()
                try { $digest = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream)) } finally { $stream.Dispose() }
                if ($digest -ne $noticeHash[0].sha256) { throw "Incorrect LodePNG notice for $rid" }
            }
            $hashEntry = @($manifest.files | Where-Object path -CEQ $asset)
            if ($nativeEntry.Count -ne 1 -or $hashEntry.Count -ne 1) { throw 'Missing or duplicate NuGet native identity.' }
            $stream = $nativeEntry[0].Open(); $sha = [Security.Cryptography.SHA256]::Create()
            try { $actual = [Convert]::ToHexString($sha.ComputeHash($stream)).ToLowerInvariant() } finally { $stream.Dispose(); $sha.Dispose() }
            if ($actual -ne $hashEntry[0].sha256) { throw "NuGet native bytes differ from manifest: $expected" }
        }
    } finally {
        $archive.Dispose()
    }
}

Assert-PackageEntries "Gua.Core" @(
    "runtimes/win-x64/native/gua.dll",
    "runtimes/linux-x64/native/libgua.so",
    "runtimes/osx-x64/native/libgua.dylib",
    "runtimes/osx-arm64/native/libgua.dylib"
)

Assert-PackageEntries "Gua.Runtime" @(
    "runtimes/win-x64/native/gua_runtime.dll",
    "runtimes/linux-x64/native/libgua_runtime.so",
    "runtimes/osx-x64/native/libgua_runtime.dylib",
    "runtimes/osx-arm64/native/libgua_runtime.dylib"
)

Assert-PackageEntries "Gua.Testing" @(
    "runtimes/win-x64/native/gua_testing.dll",
    "runtimes/linux-x64/native/libgua_testing.so",
    "runtimes/osx-x64/native/libgua_testing.dylib",
    "runtimes/osx-arm64/native/libgua_testing.dylib"
)

Write-Host "Verified native NuGet assets for $Version."
