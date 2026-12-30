# On a test computer that never had the app: installs it, starts it, lets its updater replace it
# and come back, lets the button bring the version after it, and removes it.
#   powershell -File Test-Update.ps1 <folder of Prepare-UpdateTest.ps1>
# Never on a computer that somebody uses: it takes the place and the data of the installed app.
# release-windows.ps1 -Mode update runs it in Windows Sandbox, desktop.yml on a machine of GitHub.
# Also for Windows PowerShell 5.1, the only one in the sandbox.
param([Parameter(Mandatory)][string] $Folder)
$ErrorActionPreference = 'Stop'
if (!$env:CI) { throw 'Only for a test computer.' }
$app = Join-Path $env:LOCALAPPDATA 'Programs\MuseLens'
$data = Join-Path $env:LOCALAPPDATA 'MuseLens'
foreach ($path in $app, $data) { if (Test-Path $path) { throw "The app was here before: $path" } }
$node = Join-Path $Folder 'node.exe'
$tests = Join-Path $Folder 'source\clients\desktop\tests'
function Run([string] $name, [scriptblock] $what) {
    Write-Output "== $name"
    $global:LASTEXITCODE = 0
    & $what
    if ($LASTEXITCODE) { throw "Failed with $LASTEXITCODE`: $name" }
    Write-Output "ok $name"
}
function Setup([string] $program) {
    $done = Start-Process $program -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru
    if ($done.ExitCode) { throw "$program ended with $($done.ExitCode)" }
}
# The Path of the user as it is written, with the kind of the value.
function UserPath {
    $key = Get-Item 'HKCU:\Environment'
    if ($key.GetValueNames() -notcontains 'Path') { return '' }
    "$($key.GetValueKind('Path')) $($key.GetValue('Path', '', 'DoNotExpandEnvironmentNames'))"
}
# A new terminal gets its Path from the registry.
function CommandLine([string] $before) {
    $folder = "$app\resources\helpers"
    if ((UserPath) -cne "$before;$folder") { throw "The Path of the user is: $(UserPath)" }
    $kept = $env:Path
    try {
        $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' + [Environment]::GetEnvironmentVariable('Path', 'User')
        $found = (Get-Command muselens).Source
        if ($found -ne "$folder\muselens.exe") { throw "muselens is $found" }
        cmd /c 'muselens --version'
        if ($LASTEXITCODE) { throw 'The command line does not run.' }
    } finally { $env:Path = $kept }
}
Set-ItemProperty 'HKCU:\Environment' Path '%USERPROFILE%\sample;C:\Sample Tools' -Type ExpandString
$path = UserPath
Run 'install' { Setup (Join-Path $Folder 'setup.exe') }
Run 'a new terminal finds the command line' { CommandLine $path }
Run 'install again where Windows lost what it knew of the app' {
    Remove-Item 'HKCU:\Software\MuseLens'
    # As with an app that was installed before the setup did this.
    Set-ItemProperty 'HKCU:\Environment' Path '%USERPROFILE%\sample;C:\Sample Tools' -Type ExpandString
    Setup (Join-Path $Folder 'setup.exe')
    if (!(Get-ItemProperty 'HKCU:\Software\MuseLens').Build) { throw 'The build was not written again.' }
    CommandLine $path
}
Run 'start, sign in, start again' { & $node "$tests\installed.mjs" "$app\MuseLens.exe" }
# The copy that this first start made is in the way of the next test.
Remove-Item -Recurse -Force "$data-before-*"
Run 'an update that reaches no server comes back, the next one stays' {
    $env:MUSELENS_UPDATE_APP = $app
    $env:MUSELENS_UPDATE_PACKAGE = Join-Path $Folder 'setup.exe'
    & "$Folder\update-installed.exe" --ignored --nocapture
}
if (Test-Path "$Folder\next.exe") {
    Run 'the button brings the version after it' { & $node "$tests\next.mjs" $app "$Folder\engine.exe" "$Folder\next.key" "$Folder\next.exe" }
}
Run 'after the updates it is in the Path once' { CommandLine $path }
Run 'remove' {
    Setup "$app\unins000.exe"
    if (Test-Path "$app\MuseLens.exe") { throw 'The app is still there.' }
    if (!(Test-Path $data)) { throw 'Removing the app removed its data.' }
    if ((UserPath) -cne $path) { throw "The Path of the user is left as: $(UserPath)" }
}
Write-Output 'ALL OK'
