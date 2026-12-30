#Requires -Version 7.4
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet('x64', 'arm64')]
    [string] $Architecture,
    [Parameter(Mandatory)]
    [string] $OutputDirectory,
    [ValidateSet('Cpu', 'Cuda12', 'Cuda13')]
    [string] $ProviderRuntime = 'Cpu',
    [ValidatePattern('^[0-9a-fA-F]{40}$')]
    [string] $SigningThumbprint,
    [ValidatePattern('^[0-9a-f]{40}$')]
    [string] $Revision,
    # A folder that stays, for the compiled libraries of others. Our own programs are always
    # compiled again.
    [string] $Keep,
    [switch] $Verify
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Invoke-Checked {
    param([string] $Program, [string[]] $Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "$Program failed with exit $LASTEXITCODE."
    }
}

function Test-PackagedProcessor([string] $Bundle, [string] $Runtime) {
    $resources = Join-Path $Bundle 'resources/processing'
    $manifest = Get-Content -LiteralPath (Join-Path $resources 'native-processing.json') -Raw |
        ConvertFrom-Json -AsHashtable
    $worker = Join-Path $Bundle 'resources/helpers/muselens-processor.exe'
    $start = [Diagnostics.ProcessStartInfo]::new($worker)
    $start.ArgumentList.Add('--resources')
    $start.ArgumentList.Add($resources)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
    $start.Environment.Clear()
    $start.Environment['SystemRoot'] = $env:SystemRoot
    $start.Environment['PATH'] = Join-Path $env:SystemRoot 'System32'
    $child = [Diagnostics.Process]::Start($start)
    try {
        $stdout = $child.StandardOutput.ReadToEndAsync()
        $stderr = $child.StandardError.ReadToEndAsync()
        $child.StandardInput.WriteLine('{"v":1,"type":"request","id":1,"generation":0,"op":"processing_readiness","args":{},"timeout":120}')
        $child.StandardInput.Close()
        if (!$child.WaitForExit(180000)) {
            $child.Kill($true)
            $child.WaitForExit()
            throw 'The packaged processor exceeded its readiness deadline.'
        }
        if ($child.ExitCode -ne 0 -or $stderr.Result.Length -ne 0) {
            throw 'The packaged processor did not settle cleanly.'
        }
        $response = $stdout.Result | ConvertFrom-Json -AsHashtable
        if ($response.v -ne 1 -or $response.type -cne 'response' -or
            $response.id -ne 1 -or $response.generation -ne 0 -or !$response.ok) {
            throw 'The packaged processor refused readiness.'
        }
        $ready = $response.result | ConvertFrom-Json -AsHashtable
        if ($ready.provider -cnotin @('onnx_cpu', 'onnx_cuda') -or
            ($Runtime -eq 'Cpu' -and $ready.provider -cne 'onnx_cpu') -or
            $ready.model_manifest -cne $manifest.model_manifest_sha256 -or
            $ready.preprocessing_manifest_sha256 -cne $manifest.preprocessing_manifest_sha256) {
            throw 'The packaged processor reported an unexpected runtime or model.'
        }
        return $ready.provider
    } finally {
        if (!$child.HasExited) {
            $child.Kill($true)
            [void]$child.WaitForExit(10000)
        }
        $child.Dispose()
    }
}

if (!$IsWindows -or [Environment]::OSVersion.Version.Build -lt 19041) {
    throw 'Windows 10 build 19041 or newer and PowerShell 7 are required.'
}
$nodeVersion = & node --version
if ($LASTEXITCODE -ne 0 -or $nodeVersion -notmatch '^v24\.') {
    throw 'Use the pinned Node.js 24 line.'
}
$hostArchitecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
if ($hostArchitecture -eq 'x64' -and $Architecture -eq 'arm64') {
    throw 'Build ARM64 on ARM64 Windows so package checks can execute its helpers.'
}
if ($ProviderRuntime -ne 'Cpu' -and $Architecture -ne 'x64') {
    throw 'The pinned CUDA runtime is available for Windows x64.'
}

if (![IO.Path]::IsPathFullyQualified($OutputDirectory)) {
    throw 'Choose a new absolute output directory.'
}
$outputPath = [IO.Path]::GetFullPath($OutputDirectory)
$outputParent = Split-Path -LiteralPath $outputPath
if ((Test-Path -LiteralPath $outputPath) -or !(Test-Path -LiteralPath $outputParent -PathType Container)) {
    throw 'The output directory must be new and its parent must exist.'
}
$client = Split-Path -LiteralPath $PSScriptRoot
$release = Get-Content -LiteralPath (Join-Path $client '../../release.json') -Raw | ConvertFrom-Json
if ($release.client.build -isnot [long] -or $release.client.build -lt 1 -or $release.client.build -gt 65535) { throw 'The build number has to fit into an installer version.' }
if ($release.client.version -cnotmatch '^[0-9]+\.[0-9]{2}\.[0-9]{2}$') { throw 'The version has another form.' }
$build = [int]$release.client.build
$productVersion = $release.client.version
if ($env:GITHUB_ACTIONS -eq 'true') {
    if ($env:GITHUB_SHA -cnotmatch '^[0-9a-f]{40}$' -or ($Revision -and $Revision -cne $env:GITHUB_SHA)) {
        throw 'GitHub source revision is missing or mismatched.'
    }
    $Revision = $env:GITHUB_SHA
}
$stage = Join-Path $outputParent ("sw-" + [guid]::NewGuid().ToString("N").Substring(0,12))
$target = if ($Architecture -eq 'arm64') { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
$kept = if ($Keep) { $Keep } else { $stage }
$flags = & node (Join-Path $client '../../scripts/build-paths.mjs') flags $kept
if ($LASTEXITCODE -or !$flags) { throw 'The compiler flags are missing.' }
# Our programs bring the C runtime in themselves: the one that writes captions leaves this folder.
$flags += "$([char]0x1f)-Ctarget-feature=+crt-static"
# The manifest of the linker says that no administrator is needed. Without one Windows guesses.
$flags += "$([char]0x1f)-Clink-arg=/MANIFEST:EMBED"
$environment = @{
    CARGO_TARGET_DIR = (Join-Path $kept 'cargo')
    CARGO_ENCODED_RUSTFLAGS = $flags
    MUSELENS_COMMIT = $Revision # What --version tells.
    npm_config_cache = (Join-Path $stage 'npm-cache')
    ELECTRON_CACHE = (Join-Path $stage 'electron-cache')
    ELECTRON_SKIP_BINARY_DOWNLOAD = '1'
}
$previous = @{}
$createdOutput = $false
New-Item -ItemType Directory -Path $stage | Out-Null
if ($Keep) { & (Join-Path $PSScriptRoot 'Remove-OwnPrograms.ps1') $environment.CARGO_TARGET_DIR }
try {
    foreach ($key in $environment.Keys) {
        $previous[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
        [Environment]::SetEnvironmentVariable($key, $environment[$key], 'Process')
    }
    $processing = Join-Path $stage 'processing-build'
    $processorArgs = @('-NoProfile', '-File', (Join-Path $PSScriptRoot 'Build-Processing.ps1'),
        '-Runtime', "win-$Architecture", '-ProviderRuntime', $ProviderRuntime, '-OutputDirectory', $processing)
    if ($Verify) { $processorArgs += '-Verify' }
    Write-Host '1/5  Native image processor'
    Invoke-Checked pwsh $processorArgs
    if ($Verify -and $env:GITHUB_STEP_SUMMARY) { Add-Content $env:GITHUB_STEP_SUMMARY '- [x] Native image processor and model' }

    Write-Host '2/5  Rust engine and Windows storage'
    $native = Join-Path $client '../engine'
    Invoke-Checked cargo @('+1.90.0', 'build', '--manifest-path', (Join-Path $native 'Cargo.toml'),
        '--locked', '--release', '--target', $target)
    # The command line of the app, which the server uses too.
    Invoke-Checked cargo @('+1.90.0', 'build', '--manifest-path', (Join-Path $client '../../server/Cargo.toml'),
        '--locked', '--release', '--target', $target, '-p', 'muselens-cli', '--bin', 'muselens')
    if ($Verify) {
        Invoke-Checked cargo @('+1.90.0', 'test', '--manifest-path', (Join-Path $native 'Cargo.toml'),
            '--locked', '--target', $target, '--test', 'native_pipe', '--test', 'old_journals')
        Invoke-Checked cargo @('+1.90.0', 'test', '--manifest-path', (Join-Path $native 'Cargo.toml'),
            '--locked', '--target', $target, '--lib', 'platform::windows::')
        Invoke-Checked cargo @('+1.90.0', 'test', '--manifest-path', (Join-Path $client '../caption-engine/Cargo.toml'),
            '--locked', '--target', $target)
    }
    $engine = Join-Path $environment.CARGO_TARGET_DIR "$target/release/muselens-engine.exe"
    $commands = Join-Path $environment.CARGO_TARGET_DIR "$target/release/muselens.exe"

    if ($Verify -and $env:GITHUB_STEP_SUMMARY) { Add-Content $env:GITHUB_STEP_SUMMARY '- [x] Native engine, IPC and Windows storage' }
    Write-Host '3/5  Desktop interface and native preferences'
    # The app of both systems. Only its packager lies in DesktopClient.
    $app = [IO.Path]::GetFullPath((Join-Path $client '../desktop'))
    Push-Location -LiteralPath $app
    try {
        Invoke-Checked npm.cmd @('ci', '--ignore-scripts', '--no-audit', '--no-fund')
        [Environment]::SetEnvironmentVariable('ELECTRON_SKIP_BINARY_DOWNLOAD', $null, 'Process')
        Invoke-Checked node @('node_modules/electron/install.js')
        Invoke-Checked node @('scripts/build.mjs', '--platform', 'windows')
    } finally {
        Pop-Location
    }
    Push-Location -LiteralPath (Join-Path $client 'DesktopClient')
    try {
        Invoke-Checked npm.cmd @('ci', '--ignore-scripts', '--no-audit', '--no-fund')
        Invoke-Checked node @('scripts/package.mjs', $stage, $Architecture, $engine, $commands, $processing)
    } finally {
        Pop-Location
    }

    if ($Verify -and $env:GITHUB_STEP_SUMMARY) { Add-Content $env:GITHUB_STEP_SUMMARY '- [x] Desktop interface' }
    Write-Host '4/5  Bundle'
    $bundle = Join-Path $stage "package/MuseLens-win32-$Architecture"
    # Use the architecture-specific redistributable files from the C++ toolchain.
    # The engine starts before setup can present any prerequisite prompt.
    $locator = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    $studio = & $locator -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (!$studio) { throw 'Visual Studio C++ redistributables are missing.' }
    $redist = Join-Path $studio 'VC/Redist/MSVC'
    $crt = Get-ChildItem -Path "$redist/*/$Architecture/Microsoft.VC*.CRT" -Directory |
        Where-Object { $_.Parent.Parent.Name -match '^\d+\.\d+\.\d+(\.\d+)?$' } |
        Sort-Object { [version]$_.Parent.Parent.Name } -Descending | Select-Object -First 1
    if (!$crt) { throw "Missing application-local C++ runtime for $Architecture." }
    foreach ($required in @('msvcp140.dll','vcruntime140.dll')) {
        if (!(Test-Path -LiteralPath (Join-Path $crt.FullName $required) -PathType Leaf)) { throw "Incomplete C++ runtime for $Architecture." }
    }
    Get-ChildItem -LiteralPath $crt.FullName -Filter '*.dll' -File | ForEach-Object {
        Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $bundle 'resources/helpers') -ErrorAction Stop
    }
    $signatureState = 'unsigned'
    $qualifiedProvider = $null
    if ($SigningThumbprint) {
        foreach ($file in @('MuseLens.exe', 'resources/helpers/muselens-engine.exe',
                'resources/helpers/muselens-processor.exe', 'resources/helpers/muselens-captions.exe',
                'resources/helpers/muselens.exe')) {
            $executable = Join-Path $bundle $file
            Invoke-Checked signtool @('sign', '/fd', 'SHA256', '/sha1', $SigningThumbprint, $executable)
            Invoke-Checked signtool @('verify', '/pa', $executable)
        }
        $signatureState = 'verified-local-signing'
    }
    if ($Verify) {
        $qualifiedProvider = Test-PackagedProcessor $bundle $ProviderRuntime
        # The installed app is started by desktop/tests/installed.mjs after the setup is made.
    }
    if ($Verify -and $env:GITHUB_STEP_SUMMARY) { Add-Content $env:GITHUB_STEP_SUMMARY '- [x] Packaged processor answers' }
    Write-Host '5/5  Record the verified file inventory'
    $inventory = @(Get-ChildItem -LiteralPath $bundle -Recurse -File | Sort-Object FullName | ForEach-Object {
        [ordered]@{
            path = [IO.Path]::GetRelativePath($bundle, $_.FullName).Replace('\', '/')
            bytes = $_.Length
            sha256 = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
        }
    })
    $receipt = [ordered]@{
        format = 1
        architecture = $Architecture
        build = $build
        version = $productVersion
        revision = $(if ($Revision) { $Revision } else { $null })
        runtime = $ProviderRuntime
        appSigning = $signatureState
        processorQualified = [bool]$Verify
        qualifiedProvider = $qualifiedProvider
        files = $inventory
    }
    New-Item -ItemType Directory -Path $outputPath | Out-Null
    $createdOutput = $true
    Move-Item -LiteralPath $bundle -Destination $outputPath
    $receipt | ConvertTo-Json -Depth 4 |
        Set-Content -LiteralPath (Join-Path $outputPath 'inventory.json') -Encoding utf8NoBOM
    $createdOutput = $false
    Write-Output (Join-Path $outputPath "MuseLens-win32-$Architecture/MuseLens.exe")
} catch {
    if ($createdOutput) { Remove-Item -LiteralPath $outputPath -Recurse -Force }
    throw
} finally {
    foreach ($key in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($key, $previous[$key], 'Process')
    }
    Remove-Item -LiteralPath $stage -Recurse -Force
}
