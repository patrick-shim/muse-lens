#Requires -Version 7.4
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet('win-arm64', 'win-x64')]
    [string]$Runtime,
    [Parameter(Mandatory)]
    [string]$OutputDirectory,
    [ValidateSet('Cpu', 'Cuda12', 'Cuda13')]
    [string]$ProviderRuntime = 'Cpu',
    [string]$Generator,
    [switch]$Verify
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if (!$IsWindows) { throw 'The Windows native processor requires Windows and MSVC.' }
if ($Runtime -eq 'win-arm64' -and $ProviderRuntime -ne 'Cpu') {
    throw 'The CUDA runtime packages target Windows x64 only.'
}

$projectRoot = Split-Path -Parent $PSScriptRoot
# What both systems have in common.
$sharedRoot = Join-Path (Split-Path -Parent $projectRoot) 'shared'
$destination = [IO.Path]::GetFullPath($OutputDirectory)
if (Test-Path -LiteralPath $destination) { throw 'Choose a new processor output directory.' }
$parent = Split-Path -Parent $destination
if (!(Test-Path -LiteralPath $parent -PathType Container)) { throw 'The output parent must exist.' }
$scope = Join-Path $parent ('p-' + [Guid]::NewGuid().ToString('N').Substring(0,12))
[void](New-Item -ItemType Directory -Path $scope)

function Invoke-BuildTool([string]$Name, [string[]]$Arguments) {
    & $Name @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Name failed with exit code $LASTEXITCODE." }
}

function Get-VerifiedArchive([string]$Url, [string]$Archive, [string]$Digest, [long]$ByteSize = 0) {
    Invoke-WebRequest -Uri $Url -OutFile $Archive
    if (($ByteSize -gt 0 -and (Get-Item -LiteralPath $Archive).Length -ne $ByteSize) -or
        (Get-FileHash -LiteralPath $Archive -Algorithm SHA256).Hash.ToLowerInvariant() -cne $Digest) {
        throw 'A native dependency did not match its pinned release digest.'
    }
}

function Expand-Dependency([string]$Url, [string]$Name, [string]$Digest, [long]$ByteSize = 0) {
    $archive = Join-Path $scope $Name
    Get-VerifiedArchive $Url $archive $Digest $ByteSize
    $directory = Join-Path $scope ('source-' + $Name)
    [void](New-Item -ItemType Directory -Path $directory)
    Invoke-BuildTool 'tar' @('-xf', $archive, '-C', $directory) | Out-Host
    $entries = @(Get-ChildItem -LiteralPath $directory -Force)
    if ($entries.Count -ne 1 -or !$entries[0].PSIsContainer) {
        throw 'A native dependency archive did not contain the expected source directory.'
    }
    return $entries[0].FullName
}

function Build-Dependency([string]$Name, [string]$Source, [string[]]$Options) {
    $build = Join-Path $scope ($Name + '-build')
    $install = Join-Path $scope ($Name + '-install')
    Invoke-BuildTool 'cmake' (@('-S', $Source, '-B', $build, '-A', $architecture,
        "-DCMAKE_INSTALL_PREFIX=$install") + $generatorArgs + $Options) | Out-Host
    Invoke-BuildTool 'cmake' @('--build', $build, '--config', 'Release', '--parallel', '4') | Out-Host
    Invoke-BuildTool 'cmake' @('--install', $build, '--config', 'Release') | Out-Host
    return $install
}

function Test-Worker([string]$Executable, [string]$AssetDirectory, [hashtable]$Manifest) {
    $fixtures = Join-Path $scope 'private-worker-fixtures'
    [void](New-Item -ItemType Directory -Path $fixtures)
    $user = [Security.Principal.WindowsIdentity]::GetCurrent().User
    $security = [Security.AccessControl.DirectorySecurity]::new()
    $security.SetOwner($user)
    $security.SetAccessRuleProtection($true, $false)
    $security.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        $user, 'FullControl', 'ContainerInherit,ObjectInherit', 'None', 'Allow'))
    Set-Acl -LiteralPath $fixtures -AclObject $security

    $photo = Join-Path $fixtures 'blank.png'
    $corrupt = Join-Path $fixtures 'invalid.png'
    # Two white RGBA pixels, one translucent, followed by a strict-IEND variant.
    $bytes = [Convert]::FromBase64String(
        'iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADElEQVR4nGP4DwEOACMmBzruXqH4AAAAAElFTkSuQmCC')
    [IO.File]::WriteAllBytes($photo, $bytes)
    $bytes[$bytes.Length - 1] = $bytes[$bytes.Length - 1] -bxor 1
    [IO.File]::WriteAllBytes($corrupt, $bytes)
    $fixtureRoot = Join-Path $sharedRoot 'Tests/Fixtures'
    $person = Join-Path $fixtures 'person.jpg'
    $objects = Join-Path $fixtures 'objects.jpg'
    Copy-Item -LiteralPath (Join-Path $fixtureRoot 'person-nasa.jpg') -Destination $person
    Copy-Item -LiteralPath (Join-Path $fixtureRoot 'object-fruits.jpg') -Destination $objects
    foreach ($file in @($photo, $corrupt, $person, $objects)) {
        $fileAcl = Get-Acl -LiteralPath $file
        $fileAcl.SetOwner($user)
        Set-Acl -LiteralPath $file -AclObject $fileAcl
    }
    $inspect = @{
        path = $photo
        declared_mime = 'image/png'
        expected_sha256 = (Get-FileHash -LiteralPath $photo).Hash.ToLowerInvariant()
        expected_byte_size = $bytes.Length
    }
    $badDigest = $inspect.Clone()
    $badDigest.expected_sha256 = '0' * 64
    $badEncoding = $inspect.Clone()
    $badEncoding.path = $corrupt
    $badEncoding.expected_sha256 = (Get-FileHash -LiteralPath $corrupt).Hash.ToLowerInvariant()
    $analyze = $inspect.Clone()
    $analyze.policy = @{
        contract_version = 2
        policy_sha256 = '1' * 64
        model_manifest_sha256 = $Manifest.model_manifest_sha256
        analyzer_version = $Manifest.analyzer_version
        decision_policy_version = $Manifest.decision_policy_version
        person_filter = @{ confidence_threshold = 0.4; device = 'cpu'; max_decode_pixels = 80000000 }
    }
    $jpegRequests = foreach ($photoPath in @($person, $objects)) {
        @{
            op = 'analyze_image'
            args = @{
                path = $photoPath
                declared_mime = 'image/jpeg'
                expected_sha256 = (Get-FileHash -LiteralPath $photoPath).Hash.ToLowerInvariant()
                expected_byte_size = (Get-Item -LiteralPath $photoPath).Length
                policy = $analyze.policy
            }
        }
    }
    $requests = @(
        @{ op = 'processing_readiness'; args = @{} }
        @{ op = 'inspect_image'; args = $inspect }
        @{ op = 'inspect_image'; args = $badDigest }
        @{ op = 'inspect_image'; args = $badEncoding }
        @{ op = 'analyze_image'; args = $analyze }
    ) + $jpegRequests
    $config = [Diagnostics.ProcessStartInfo]::new($Executable)
    $config.ArgumentList.Add('--resources')
    $config.ArgumentList.Add($AssetDirectory)
    $config.UseShellExecute = $false
    $config.CreateNoWindow = $true
    $config.RedirectStandardInput = $true
    $config.RedirectStandardOutput = $true
    $config.RedirectStandardError = $true
    $config.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
    $config.StandardOutputEncoding = [Text.UTF8Encoding]::new($false, $true)
    $config.Environment['PATH'] = [Environment]::SystemDirectory + [IO.Path]::PathSeparator +
        (Split-Path -Parent $Executable)
    # The engine keeps a photo open with write and delete access while the worker looks at it.
    $held = @(foreach ($file in @($photo, $corrupt, $person, $objects)) {
        [IO.FileStream]::new($file, 'Open', 'ReadWrite', 'ReadWrite, Delete', 4096, 'DeleteOnClose')
    })
    $process = [Diagnostics.Process]::Start($config)
    try {
        $output = $process.StandardOutput.ReadToEndAsync()
        $diagnostics = $process.StandardError.ReadToEndAsync()
        for ($index = 0; $index -lt $requests.Count; $index++) {
            $frame = @{ v = 1; type = 'request'; id = $index + 1; generation = 0; timeout = 120 }
            $process.StandardInput.WriteLine(($frame + $requests[$index] | ConvertTo-Json -Depth 8 -Compress))
        }
        $process.StandardInput.Close()
        if (!$process.WaitForExit(180000) -or $process.ExitCode -ne 0 -or $diagnostics.Result.Length -ne 0) {
            throw 'The native worker did not settle cleanly.'
        }
        $lines = @($output.Result.TrimEnd() -split '\r?\n')
        if ($lines.Count -ne $requests.Count) { throw 'The native worker response count differed.' }
        $results = for ($index = 0; $index -lt $lines.Count; $index++) {
            $response = $lines[$index] | ConvertFrom-Json -AsHashtable
            if ($response.v -ne 1 -or $response.type -cne 'response' -or
                $response.id -ne $index + 1 -or $response.generation -ne 0) {
                throw 'The native worker response binding differed.'
            }
            if ($index -in @(2, 3)) {
                if ($response.ok -or $response.code -cne 'processing_failed') {
                    throw 'The native worker accepted an invalid original.'
                }
                if ($response.reason -cne @{ 2 = 'digest'; 3 = 'decode' }[$index]) {
                    throw 'The native worker gave another reason for an invalid original.'
                }
            } else {
                if (!$response.ok) { throw 'The native worker refused a qualified fixture request.' }
                $response.result | ConvertFrom-Json -AsHashtable
            }
        }
        $ready, $inspected, $analyzed, $personResult, $objectResult = $results
        if ($ready.provider -cnotin @('onnx_cpu', 'onnx_cuda') -or
            ($ProviderRuntime -eq 'Cpu' -and $ready.provider -cne 'onnx_cpu') -or
            $ready.model_manifest -cne $Manifest.model_manifest_sha256 -or $inspected.mime -cne 'image/png' -or
            $inspected.width -ne 2 -or $inspected.height -ne 1 -or $inspected.sha256 -cne $inspect.expected_sha256 -or
            $analyzed.analysis.runtime_provider -cne 'onnx_cpu' -or $analyzed.analysis.had_error -or
            $analyzed.analysis.decision -cne 'no_human' -or !$analyzed.analysis.evidence.has_alpha -or
            $analyzed.analysis.runtime_versions.native_decoder -cne 'Windows Imaging Component/sRGB-v1') {
            throw 'The worker readiness, WIC inspection or actual person inference differed.'
        }
        if ($personResult.analysis.had_error -or $objectResult.analysis.had_error -or
            $personResult.analysis.runtime_provider -cne 'onnx_cpu' -or
            $objectResult.analysis.runtime_provider -cne 'onnx_cpu' -or
            $personResult.analysis.decision -cne 'human' -or
            $objectResult.analysis.decision -cne 'no_human') {
            throw 'The JPEG person decision fixtures differed.'
        }
        Write-Host "Windows worker accepted its private fixtures; auto=$($ready.provider), explicit=onnx_cpu."
    } finally {
        if (!$process.HasExited) {
            $process.Kill($true)
            if (!$process.WaitForExit(10000)) { throw 'The native worker did not exit after termination.' }
        }
        $process.Dispose()
        foreach ($file in $held) { $file.Dispose() }
    }
}

try {
    $architecture = if ($Runtime -eq 'win-arm64') { 'ARM64' } else { 'x64' }
    $generatorArgs = @()
    if ($Generator) { $generatorArgs = @('-G', $Generator) }
    $resources = Join-Path $sharedRoot 'Resources'
    $manifestPath = Join-Path $resources 'native-processing.json'
    $expectedManifest = 'a37e57aaed8f2e3905be70c2566ae0f94aec2249bd0b3d5ef5c0b722abbace8d'
    if ((Get-FileHash -LiteralPath $manifestPath -Algorithm SHA256).Hash.ToLowerInvariant() -cne $expectedManifest) {
        throw 'The shared processing manifest differs from the pinned contract.'
    }
    $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json -AsHashtable
    $runtimeSuffix = switch ($ProviderRuntime) {
        'Cpu' { '' }
        'Cuda12' { '-gpu_cuda12' }
        'Cuda13' { '-gpu_cuda13' }
    }
    $cudaMajor = switch ($ProviderRuntime) {
        'Cpu' { 0 }
        'Cuda12' { 12 }
        'Cuda13' { 13 }
    }
    $archiveName = "onnxruntime-${Runtime}${runtimeSuffix}-$($manifest.runtime.version).zip"
    $runtimeArtifact = $manifest.runtime.artifacts[$archiveName]
    $ort = Expand-Dependency $runtimeArtifact.source_url $archiveName $runtimeArtifact.sha256 $runtimeArtifact.byte_size
    $json = Expand-Dependency 'https://github.com/nlohmann/json/releases/download/v3.12.0/json.tar.xz' `
        'json-3.12.0.tar.xz' '42f6e95cad6ec532fd372391373363b62a14af6d771056dbfc86160e6dfff7aa'
    $zlibSource = Expand-Dependency 'https://github.com/madler/zlib/releases/download/v1.4/zlib-1.4.tar.gz' `
        'zlib-1.4.tar.gz' '02dd159783677a749c04adbdd02b55b8a2bcc7e054f51b76b549199a916ad584'
    $zlib = Build-Dependency 'zlib' $zlibSource @(
        '-DZLIB_BUILD_SHARED=OFF', '-DZLIB_BUILD_STATIC=ON', '-DZLIB_BUILD_TESTING=OFF')
    $zlibLibrary = @(Get-ChildItem -LiteralPath (Join-Path $zlib 'lib') -Filter '*.lib')
    if ($zlibLibrary.Count -ne 1) { throw 'The static zlib library is missing or ambiguous.' }

    $jpegSource = Expand-Dependency 'https://github.com/libjpeg-turbo/libjpeg-turbo/releases/download/3.2.0/libjpeg-turbo-3.2.0.tar.gz' `
        'libjpeg-turbo-3.2.0.tar.gz' '6f30092cef9fb839779646608f4ee14ae3cbac989c47fa05e841b0841f09878e'
    $jpeg = Build-Dependency 'jpeg' $jpegSource @('-DENABLE_SHARED=OFF', '-DENABLE_STATIC=ON',
        '-DWITH_SIMD=OFF', '-DWITH_TURBOJPEG=ON', '-DWITH_TOOLS=OFF', '-DWITH_CRT_DLL=ON', '-DCMAKE_C_FLAGS=/utf-8')

    $pngSource = Expand-Dependency 'https://codeload.github.com/pnggroup/libpng/tar.gz/95ab3fdca83ea294efd3b092e9a53c5a39886444' `
        'libpng-1.6.57.tar.gz' '94545cd40229f31bb2edc48843a2697adf27bc8c8e979ae3d22f83f39915ad96'
    $png = Build-Dependency 'png' $pngSource @('-DPNG_SHARED=OFF', '-DPNG_STATIC=ON',
        '-DPNG_TESTS=OFF', '-DPNG_TOOLS=OFF', '-DPNG_HARDWARE_OPTIMIZATIONS=OFF',
        "-DZLIB_INCLUDE_DIR=$(Join-Path $zlib 'include')", "-DZLIB_LIBRARY=$($zlibLibrary[0].FullName)")

    $stage = Join-Path $scope 'stage'
    $build = Join-Path $scope 'worker-build'
    [void](New-Item -ItemType Directory -Path $stage)
    Invoke-BuildTool 'cmake' (@('-S', (Join-Path $projectRoot 'NativeProcessing'), '-B', $build, '-A', $architecture,
        "-DORT_ROOT=$ort", "-DJSON_ROOT=$json", "-DJPEG_ROOT=$jpeg", "-DPNG_ROOT=$png",
        "-DZLIB_ROOT=$zlib", "-DZLIB_LIBRARY=$($zlibLibrary[0].FullName)",
        "-DMUSELENS_CUDA_MAJOR=$cudaMajor",
        "-DMUSELENS_PROCESSING_TESTS=$(if ($Verify) { 'ON' } else { 'OFF' })") + $generatorArgs)
    Invoke-BuildTool 'cmake' @('--build', $build, '--config', 'Release', '--parallel', '4')

    $worker = Join-Path $build 'Release/muselens-processor.exe'
    $ortLib = Join-Path $ort 'lib'
    $required = @('onnxruntime.dll')
    if ($ProviderRuntime -ne 'Cpu') {
        $required += @('onnxruntime_providers_cuda.dll', 'onnxruntime_providers_shared.dll')
    }
    foreach ($name in $required) {
        if (!(Test-Path -LiteralPath (Join-Path $ortLib $name) -PathType Leaf)) {
            throw 'The pinned ONNX Runtime package did not include the selected provider runtime.'
        }
    }
    Copy-Item -LiteralPath $worker -Destination $stage
    Get-ChildItem -LiteralPath $ortLib -Filter 'onnxruntime*.dll' |
        Copy-Item -Destination $stage

    $bundleResources = Join-Path $stage 'resources'
    [void](New-Item -ItemType Directory -Path $bundleResources)
    Copy-Item -LiteralPath $manifestPath -Destination $bundleResources
    foreach ($directory in @('Models', 'Licenses')) {
        Copy-Item -LiteralPath (Join-Path $resources $directory) -Destination $bundleResources -Recurse
    }
    $licenses = Join-Path $bundleResources 'Licenses'
    Copy-Item -LiteralPath (Join-Path $json 'LICENSE.MIT') -Destination (Join-Path $licenses 'nlohmann-json.LICENSE')
    Copy-Item -LiteralPath (Join-Path $zlibSource 'LICENSE') -Destination (Join-Path $licenses 'zlib.LICENSE') -Force
    Copy-Item -LiteralPath (Join-Path $ort 'LICENSE') -Destination (Join-Path $licenses 'ONNXRuntime.LICENSE') -Force
    Copy-Item -LiteralPath (Join-Path $ort 'ThirdPartyNotices.txt') -Destination (Join-Path $licenses 'ONNXRuntime.NOTICES') -Force

    $model = $manifest.model_artifacts.models.yolo11_person
    $modelPath = Join-Path $bundleResources "Models/$($model.filename)"
    if ((Get-Item -LiteralPath $modelPath).Length -ne $model.byte_size -or
        (Get-FileHash -LiteralPath $modelPath -Algorithm SHA256).Hash.ToLowerInvariant() -cne $model.sha256) {
        throw 'The YOLO11n model failed pinned size or digest verification.'
    }

    if ($Verify) {
        Invoke-BuildTool 'ctest' @('--test-dir', $build, '-C', 'Release', '--output-on-failure',
            '--no-tests=error', '--timeout', '120')
        Test-Worker (Join-Path $stage 'muselens-processor.exe') $bundleResources $manifest
    }
    # Windows still looks into the programs that were just written or run, and lets nobody move
    # their folder until then.
    for ($try = 1; ; $try++) {
        try { [IO.Directory]::Move($stage, $destination); break }
        catch { if ($try -ge 30 -or (Test-Path -LiteralPath $destination)) { throw } }
        Start-Sleep -Seconds 1
    }
    Write-Output $destination
} finally {
    Remove-Item -LiteralPath $scope -Recurse -Force
}
