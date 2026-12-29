#Requires -Version 7.4
# Tests and packages the app on a Windows x64 PC, without GitHub Actions.
#   pwsh -File scripts\release-windows.ps1 -Mode test|package -Work C:\sb1
#   pwsh -File scripts\release-windows.ps1 -Mode update -Package C:\sb1 -Work C:\sb2
# `update` takes the setup that `package` made and tries in Windows Sandbox, a Windows that is gone
# afterwards, that the installed app changes to the version after it and comes back from one that
# does not work. That Windows has no network and sees two folders below the one of this run.
# Works in that new folder, in this checkout and in temporary folders. It never installs or
# starts an installed app, reads the data of one or opens Instagram. Some tests show a window
# for a moment. A failed step does not stop the ones that follow. Keep the folder name short.
# Do not run it as administrator: what it makes would then belong to the administrators.
param(
    [Parameter(Mandatory)][ValidateSet('test', 'package', 'update')][string] $Mode,
    [Parameter(Mandatory)][string] $Work,
    [string] $Package
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$repo = Split-Path $PSScriptRoot
$clients = Join-Path $repo 'clients'
if (([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators')) { throw 'Start this without administrator rights.' }
foreach ($tool in 'node', 'npm', 'cargo', 'rustup', 'cmake', 'git') {
    if (!(Get-Command $tool -ErrorAction Ignore)) { throw "Missing: $tool" }
}
if ((node --version) -notmatch '^v24\.') { throw 'Needs Node.js 24.' }
if ($Mode -ne 'test') { $null = & "$clients/windows/Scripts/Find-InnoSetup.ps1" }
if ($Mode -eq 'update') {
    $sandbox = Join-Path $env:SystemRoot 'System32/WindowsSandbox.exe'
    if (!(Test-Path $sandbox)) { throw 'Missing: Windows Sandbox. The owner turns it on once in "Turn Windows features on or off", and Windows starts again. Windows Home has none.' }
    if (Get-Process 'WindowsSandbox*' -ErrorAction Ignore) { throw 'A sandbox is open. Close it first: there can be only one.' }
    if (![IO.Path]::IsPathFullyQualified("$Package")) { throw 'Name with -Package the full path of the folder that -Mode package worked in.' }
    $packaged = "$Package/payloads/x64"
    $setup = @(Get-ChildItem "$Package/setup/*-Windows-Setup.exe" -ErrorAction Ignore)
    if ($setup.Count -ne 1) { throw 'That folder of -Package has no setup in it.' }
    if ((Get-Content "$packaged/inventory.json" -Raw | ConvertFrom-Json).revision -cne (git -C $repo rev-parse HEAD)) { throw 'That package was made from another commit.' }
}
if (git -C $repo status --porcelain) { throw 'This checkout has changes.' }
# Other code has another number, or nobody sees that it is another app.
if ($Mode -eq 'package') { $null = node "$repo/scripts/release.mjs" --used client }
if (![IO.Path]::IsPathFullyQualified($Work) -or (Test-Path $Work)) { throw 'Name a new folder with its full path.' }
$null = New-Item -ItemType Directory "$Work/logs"
$revision = git -C $repo rev-parse HEAD
$failed = @()
function Step([string] $name, [string] $folder, [scriptblock] $what) {
    $log = Join-Path $Work "logs/$($name.Replace(' ', '-')).log"
    $clock = [Diagnostics.Stopwatch]::StartNew()
    Push-Location (Join-Path $repo $folder)
    try {
        & $what *> $log
        Write-Host "ok      $name ($([int]$clock.Elapsed.TotalSeconds) s)"
    } catch {
        Add-Content $log "$_"
        Write-Host "FAILED  $name ($([int]$clock.Elapsed.TotalSeconds) s) $log"
        $script:failed += $name
    } finally { Pop-Location }
}
$engine = 'clients/engine'; $captions = 'clients/caption-engine'; $commands = 'server'
$app = 'clients/desktop'
Write-Host "$revision, $Mode, $Work"
Step 'release number' '.' { node scripts/release.mjs }
Step 'rust' '.' { rustup toolchain install 1.90.0 --profile minimal -c rustfmt -c clippy --no-self-update }
if ($Mode -eq 'test') {
    $env:CARGO_TARGET_DIR = Join-Path $Work 'cargo'
    $built = Join-Path $env:CARGO_TARGET_DIR 'debug'
    Step 'engine format' $engine { cargo +1.90.0 fmt -- --check }
    Step 'engine lint' $engine { cargo +1.90.0 clippy --locked --all-targets -- -D warnings }
    Step 'engine tests' $engine { cargo +1.90.0 test --locked --no-fail-fast }
    Step 'engine programs' $engine { cargo +1.90.0 build --locked }
    Step 'captions format' $captions { cargo +1.90.0 fmt -- --check }
    Step 'captions lint' $captions { cargo +1.90.0 clippy --locked --all-targets --all-features -- -D warnings }
    Step 'captions tests' $captions { cargo +1.90.0 test --locked --all-features --no-fail-fast }
    Step 'command line lint' $commands { cargo +1.90.0 clippy --locked -p muselens-cli -p muselens-logs --all-targets -- -D warnings }
    Step 'command line tests' $commands { cargo +1.90.0 test --locked -p muselens-cli -p muselens-logs --no-fail-fast }
    Step 'command line program' $commands { cargo +1.90.0 build --locked -p muselens-cli --bin muselens }
    Step 'packages of the app' $app { npm ci --ignore-scripts --no-fund --no-audit; node node_modules/electron/install.js }
    Step 'app' $app { npm test }
    Step 'private files' $app { $env:MUSELENS_TEST_ENGINE = "$built\muselens-engine.exe"; node --test tests/host/windows-files.mjs }
    Step 'going back' $app { node tests/going-back.mjs "$built\muselens-engine.exe" }
    Step 'moved folder' $app { node tests/moving-windows.mjs $built }
    Step 'app with its engine' $app { $env:MUSELENS_HELPERS = $built; node tests/smoke.mjs; node tests/command-line.mjs "$built\muselens.exe" }
    Step 'window out of sight' $app { node tests/hidden.mjs }
    Step 'window without use' $app { node tests/presence.mjs }
} elseif ($Mode -eq 'update') {
    $test = Join-Path $Work 'test'; $result = Join-Path $Work 'result'
    $null = New-Item -ItemType Directory $result
    Step 'programs of the test' '.' { & "$clients/windows/Scripts/Prepare-UpdateTest.ps1" -Setup $setup[0] -App "$packaged/MuseLens-win32-x64" -OutputDirectory $test }
    if (!$failed) {
        Set-Content "$test/run.cmd" -Encoding ascii @(
            '@echo off', 'set CI=1'
            'powershell -NoProfile -ExecutionPolicy Bypass -File C:\test\source\clients\windows\Scripts\Test-Update.ps1 C:\test > C:\result\log.txt 2>&1'
            '>C:\result\ended.txt echo %errorlevel%', 'shutdown /s /t 5')
        $folders = foreach ($one in @($test, 'C:\test', 'true'), @($result, 'C:\result', 'false')) {
            "<MappedFolder><HostFolder>$([Security.SecurityElement]::Escape([IO.Path]::GetFullPath($one[0])))</HostFolder><SandboxFolder>$($one[1])</SandboxFolder><ReadOnly>$($one[2])</ReadOnly></MappedFolder>"
        }
        Set-Content "$Work/update.wsb" "<Configuration><Networking>Disable</Networking><VGpu>Disable</VGpu><ClipboardRedirection>Disable</ClipboardRedirection><AudioInput>Disable</AudioInput><MemoryInMB>8192</MemoryInMB><MappedFolders>$folders</MappedFolders><LogonCommand><Command>C:\test\run.cmd</Command></LogonCommand></Configuration>"
        Step 'update in the sandbox' '.' {
            Start-Process $sandbox -ArgumentList "`"$([IO.Path]::GetFullPath("$Work/update.wsb"))`"" -WindowStyle Minimized
            $deadline = (Get-Date).AddMinutes(30)
            while (!(Test-Path "$result/ended.txt")) {
                if ((Get-Date) -gt $deadline) { throw "The sandbox did not end within 30 minutes. How far it came: $result/log.txt. Close its window." }
                Start-Sleep 5
            }
            Get-Content "$result/log.txt"
            if ((Get-Content "$result/log.txt" -Tail 1) -cne 'ALL OK') { throw 'The update did not work.' }
        }
        if (Test-Path "$result/log.txt") { Select-String '^(== |ok |ALL OK)' "$result/log.txt" | ForEach-Object { Write-Host $_.Line } }
    }
} else {
    $scripts = Join-Path $clients 'windows/Scripts'
    $null = New-Item -ItemType Directory "$Work/payloads"
    Step 'app' '.' { pwsh -NoProfile -File "$scripts/Build-Windows.ps1" -Architecture x64 -ProviderRuntime Cpu -OutputDirectory "$Work/payloads/x64" -Revision $revision -Verify }
    Step 'licenses' '.' { & "$Work/payloads/x64/MuseLens-win32-x64/resources/helpers/muselens.exe" licenses | Out-Null }
    Step 'setup' '.' { pwsh -NoProfile -File "$scripts/Build-Installer.ps1" -InputDirectory "$Work/payloads" -OutputDirectory "$Work/setup" -Revision $revision -Architectures x64 }
    Step 'going back' $app { node tests/going-back.mjs "$Work/payloads/x64/MuseLens-win32-x64/resources/helpers/muselens-engine.exe" }
    if (Test-Path "$Work/setup/*.exe") { Get-ChildItem "$Work/setup/*.exe" | ForEach-Object { Write-Host "$($_.FullName) $($_.Length)"; Write-Host "SHA-256 $((Get-FileHash $_).Hash.ToLower())" }; Write-Host 'Once it is installed and open: node scripts/in-use.mjs' }
}
if ($failed) { $failed | ForEach-Object { Write-Host "FAILED: $_" }; exit 1 }
Write-Host 'ALL OK'
