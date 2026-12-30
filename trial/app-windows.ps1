Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$script:n = 0
function Look($what, $wait = 3) {
  Start-Sleep $wait; $script:n++
  try {
    $b = [Windows.Forms.SystemInformation]::VirtualScreen
    $p = New-Object Drawing.Bitmap $b.Width, $b.Height
    $g = [Drawing.Graphics]::FromImage($p); $g.CopyFromScreen($b.X, $b.Y, 0, 0, $p.Size)
    $m = New-Object IO.MemoryStream
    $c = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | ? MimeType -eq 'image/jpeg'
    $q = New-Object Drawing.Imaging.EncoderParameters 1; $q.Param[0] = New-Object Drawing.Imaging.EncoderParameter ([Drawing.Imaging.Encoder]::Quality, 55L)
    $p.Save($m, $c, $q); Write-Host "@@SHOT $($script:n)-$what $([Convert]::ToBase64String($m.ToArray()))"
  } catch { Write-Host "no picture: $_" }
  Get-Process | ? MainWindowTitle | % { Write-Host "window: $($_.ProcessName) | $($_.MainWindowTitle)" }
}
Add-Type -Name M -Namespace W -MemberDefinition '[DllImport("user32.dll")] public static extern bool SetCursorPos(int x,int y); [DllImport("user32.dll")] public static extern void mouse_event(uint f,uint x,uint y,uint d,int e);'
function Click($x, $y) { [W.M]::SetCursorPos($x, $y) | Out-Null; Start-Sleep -m 300; [W.M]::mouse_event(2,0,0,0,0); [W.M]::mouse_event(4,0,0,0,0); Write-Host "click $x $y" }
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A = [Windows.Automation.AutomationElement]
Add-Type -Name S -Namespace W -MemberDefinition '[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h,int c);'
function Clear-Desk { Get-Process WindowsTerminal, wsl, hosted-compute-agent, conhost, OpenConsole -ErrorAction 0 | ? MainWindowHandle -ne 0 | % { [W.S]::ShowWindow($_.MainWindowHandle, 6) | Out-Null } }
function All { $A::RootElement.FindAll('Children', [Windows.Automation.Condition]::TrueCondition) | ? { $_.Current.Name -match 'MuseLens|Setup|Instagram' -and $_.Current.Name -notmatch 'hosted-compute' } |
  % { $_.FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition) } }
function Read-App { All | % { $c = $_.Current; if ($c.Name) { "$($c.ControlType.ProgrammaticName -replace 'ControlType.') | $($c.Name)" } } | select -Unique -First 60 | % { Write-Host "  $_" } }
function Raise { Get-Process SystemPropertiesAdvanced, rundll32, sysdm -ErrorAction 0 | Stop-Process -Force -ErrorAction 0; [Windows.Forms.SendKeys]::SendWait('{ESC}'); Clear-Desk; Start-Process "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\MuseLens.lnk"; Start-Sleep 3 }
function Press($name) {
  Clear-Desk; Start-Sleep 1
  for ($i = 0; $i -lt 6; $i++) {
    $e = All | ? { $_.Current.Name -match "^$name" -and $_.Current.ControlType.ProgrammaticName -match 'Button|Hyperlink|TabItem|Custom|Pane' } | select -First 1
    if ($e) { $r = $e.Current.BoundingRectangle; Click ([int]($r.X + $r.Width / 2)) ([int]($r.Y + $r.Height / 2)); Write-Host "pressed $($e.Current.Name)"; return }
    Start-Sleep 3 }
  Write-Host "NOT ON THE SCREEN: $name" }
Get-ComputerInfo OsName, OsVersion | Out-String | Write-Host; whoami
Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' | Select EnableLUA, ConsentPromptBehaviorAdmin | Out-String | Write-Host
Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer' | Select SmartScreenEnabled | Out-String | Write-Host
Look desktop
$d = "$HOME\Downloads"; mkdir $d -Force | Out-Null; $f = "$d\MuseLens-Windows-Setup.exe"
curl.exe -fsSL -o $f https://github.com/patrick-shim/muse-lens/releases/latest/download/MuseLens-Windows-Setup.exe
Set-Content -Path $f -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3`r`nHostUrl=https://github.com/"   # as a browser marks it
if ((Get-CimInstance Win32_OperatingSystem).Caption -match '11') { 1..4 | % { Click 867 657; Start-Sleep 4 }; Look after-privacy 10 }
Get-Process wsl -ErrorAction 0 | Stop-Process -Force -ErrorAction 0
explorer.exe $f
Look warning 10; Click 298 224; Look more-info 3; Click 590 551; Look run-anyway 8
Read-App; Press 'Install'; Look installing 5; Look installed 30; Read-App; Get-Process wsl -ErrorAction 0 | Stop-Process -Force -ErrorAction 0; Clear-Desk; Look app 20; Read-App
Get-ChildItem "$env:LOCALAPPDATA\Programs", "$env:LOCALAPPDATA" -ErrorAction 0 | ? Name -match 'Muse' | Out-String | Write-Host
Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\* -ErrorAction 0 | Select DisplayName, DisplayVersion, InstallLocation | Out-String | Write-Host
Get-Process | ? ProcessName -match 'muse|scrapper' | Select ProcessName, Path | Out-String | Write-Host
Get-ChildItem "$env:APPDATA\Microsoft\Windows\Start Menu\Programs" -Filter Muse* | Out-String | Write-Host
Start-Process "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\MuseLens.lnk"; Look opened-by-owner 8
if (Test-Path "$HOME\trial\server.qcow2") {
  for ($i = 0; $i -lt 60; $i++) { if (Get-Content "$HOME\server.log" | sls 'SERVER AWAKE') { break }; Start-Sleep 10 }
  Get-Content "$HOME\server.log" -Tail 25 | Write-Host
  Press '(Connect|연결하기)$'; Look connect; Read-App
  [Windows.Forms.SendKeys]::SendWait('http://192.168.0.10:8081'); Look typed; Press '(Ask to connect|연결 요청)$'; Look asked 6; Read-App
  Push-Location "$HOME\trial"; Copy-Item "$PSScriptRoot\app-accept.mjs" .; node app-accept.mjs http://192.168.0.10:8081 a-new-password-1 accept; Pop-Location
  Look connected 5; Raise; Look connected-raised 3; Read-App; Press '(Add a profile|프로필 추가)$'; Look add-profile; Read-App
  [Windows.Forms.SendKeys]::SendWait('instagram{TAB}'); Look named 2; Press '(Add|추가|Next|Save)$'; Look added 8; Read-App
  Raise; Press '(Collection|수집)$'; Look collection; Press '(Get new photos|새 사진 받기)$'; Look login 40; Read-App; Look login-later 60; Read-App; Press 'Open it yourself'; Look login-own 25; Read-App
}
$p = [Environment]::GetEnvironmentVariable('Path','User'); Write-Host "user path: $p"
Start-Process powershell -ArgumentList '-NoExit','-Command','muselens app status'; Look command 12
$m = "$env:LOCALAPPDATA\Programs\MuseLens\resources\helpers\muselens.exe"; & $m --language en app status | Out-String | Write-Host; & $m --language en app log 2>&1 | select -Last 40 | Out-String | Write-Host
Get-ChildItem "$env:LOCALAPPDATA\MuseLens\Operations\logs" | Out-String | Write-Host
Get-ChildItem "$env:LOCALAPPDATA\MuseLens\Operations\logs\*.jsonl" | % { Write-Host "== $_"; Get-Content $_ -Tail 40 | % { $_.Substring(0, [Math]::Min(400, $_.Length)) } | Write-Host }
curl.exe -sSI -m 20 https://www.instagram.com/accounts/login/ | select -First 5 | Write-Host
exit 0
