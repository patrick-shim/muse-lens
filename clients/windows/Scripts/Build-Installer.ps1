#Requires -Version 7.4
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $InputDirectory,
    [Parameter(Mandatory)][string] $OutputDirectory,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-f]{40}$')][string] $Revision,
    # One setup holds each of these. Without arm64 it refuses Windows on ARM.
    [ValidateSet('x64', 'arm64')][string[]] $Architectures = @('x64', 'arm64')
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Build the installer on Windows with Inno Setup 6.' }
$inputPath = (Resolve-Path -LiteralPath $InputDirectory).Path
if (![IO.Path]::IsPathFullyQualified($OutputDirectory)) { throw 'Choose a new absolute output directory.' }
$outputPath = [IO.Path]::GetFullPath($OutputDirectory)
if ((Test-Path -LiteralPath $outputPath) -or !(Test-Path -LiteralPath (Split-Path $outputPath) -PathType Container)) {
    throw 'The output directory must be new and its parent must exist.'
}
$release = Get-Content -LiteralPath (Join-Path $PSScriptRoot '../../../release.json') -Raw | ConvertFrom-Json
if ($release.client.build -isnot [long] -or $release.client.build -lt 1 -or $release.client.build -gt 65535) { throw 'The build number has to fit into an installer version.' }
if ($release.client.version -cnotmatch '^[0-9]+\.[0-9]{2}\.[0-9]{2}$') { throw 'The version has another form.' }
$build = [int]$release.client.build
$productVersion = $release.client.version
$name = $release.name
$parts = $productVersion.Split('.') | ForEach-Object { [int]$_ }
if (@($parts | Where-Object { $_ -gt 65535 }).Count) { throw 'Product version exceeds Windows version limits.' }
$windowsVersion = ($parts -join '.') + ".$build"
if ($env:GITHUB_ACTIONS -eq 'true' -and $env:GITHUB_SHA -cne $Revision) { throw 'Requested revision differs from GitHub source.' }
if ($Architectures -cnotcontains 'x64') { throw 'The setup always holds x64.' }
foreach ($architecture in $Architectures) {
    $root = Join-Path $inputPath $architecture
    $inventory = Get-Content -LiteralPath (Join-Path $root 'inventory.json') -Raw | ConvertFrom-Json -AsHashtable
    if ($inventory.format -ne 1 -or $inventory.architecture -cne $architecture -or
        ($inventory.build -isnot [int] -and $inventory.build -isnot [long]) -or $inventory.build -ne $build -or
        $inventory.version -cne $productVersion -or $inventory.revision -cne $Revision -or
        $inventory.runtime -cne 'Cpu' -or $inventory.processorQualified -ne $true -or
        $inventory.qualifiedProvider -cne 'onnx_cpu' -or @($inventory.files).Count -eq 0) {
        throw "The $architecture package lacks matching CPU qualification."
    }
    $bundle = Join-Path $root "MuseLens-win32-$architecture"
    foreach ($directory in @($root, $bundle)) {
        $directoryItem = Get-Item -LiteralPath $directory
        if (!$directoryItem.PSIsContainer -or ($directoryItem.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Package roots must be real directories.'
        }
    }
    $expected = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($entry in $inventory.files) {
        $relative = $entry.path
        if ($relative -isnot [string] -or $relative -match '[\\:]|^/|(^|/)\.\.?(/|$)' -or
            $relative.Length -eq 0 -or !$expected.Add($relative) -or
            $entry.sha256 -cnotmatch '^[0-9a-f]{64}$' -or $entry.bytes -isnot [long] -and $entry.bytes -isnot [int]) {
            throw "The $architecture inventory contains an invalid file entry."
        }
        $file = Get-Item -LiteralPath (Join-Path $bundle $relative)
        if ($file.PSIsContainer -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
            $file.Length -ne $entry.bytes -or
            (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant() -cne $entry.sha256) {
            throw "The $architecture package failed byte verification."
        }
    }
    $actual = @(Get-ChildItem -LiteralPath $bundle -Recurse -Force)
    foreach ($item in $actual) {
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Package links are forbidden.' }
        if (!$item.PSIsContainer -and !$expected.Contains([IO.Path]::GetRelativePath($bundle, $item.FullName).Replace('\', '/'))) {
            throw "The $architecture package contains an uninventoried file."
        }
    }
    if (@($actual | Where-Object { !$_.PSIsContainer }).Count -ne $expected.Count -or
        !$expected.Contains('MuseLens.exe') -or !$expected.Contains('resources/helpers/muselens-engine.exe') -or
        !$expected.Contains('resources/helpers/muselens-processor.exe') -or
        !$expected.Contains('resources/helpers/muselens.exe') -or
        !$expected.Contains('resources/helpers/muselens-captions.exe') -or
        !$expected.Contains('resources/THIRD-PARTY-NOTICES.txt')) { throw 'The package tree is incomplete.' }
}
$compiler = & (Join-Path $PSScriptRoot 'Find-InnoSetup.ps1')
New-Item -ItemType Directory -Path $outputPath | Out-Null
try {
    $arm = if ($Architectures -ccontains 'arm64') { @('/DArm64') } else { @() }
    & $compiler '/Qp' @arm "/DPackageRoot=$inputPath" "/DInstallerOutput=$outputPath" "/DWindowsBuild=$build" "/DProductVersion=$productVersion" "/DWindowsVersion=$windowsVersion" "/DRevision=$Revision" "/DProductName=$name" (Join-Path $PSScriptRoot 'MuseLens.iss')
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath (Join-Path $outputPath "$name-Windows-Setup.exe") -PathType Leaf)) {
        throw 'Inno Setup failed to produce the Windows installer.'
    }
    Write-Output (Join-Path $outputPath "$name-Windows-Setup.exe")
} catch {
    Remove-Item -LiteralPath $outputPath -Recurse -Force
    throw
}
