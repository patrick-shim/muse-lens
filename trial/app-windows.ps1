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
Get-ComputerInfo OsName, OsVersion | Out-String | Write-Host; whoami
Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System' | Select EnableLUA, ConsentPromptBehaviorAdmin | Out-String | Write-Host
Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer' | Select SmartScreenEnabled | Out-String | Write-Host
Look desktop
$d = "$HOME\Downloads"; mkdir $d -Force | Out-Null; $f = "$d\MuseLens-Windows-Setup.exe"
curl.exe -fsSL -o $f https://github.com/patrick-shim/muse-lens/releases/latest/download/MuseLens-Windows-Setup.exe
Set-Content -Path $f -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3`r`nHostUrl=https://github.com/"   # as a browser marks it
if ((Get-CimInstance Win32_OperatingSystem).Caption -match '11') { 1..4 | % { Click 867 657; Start-Sleep 4 }; Look after-privacy 10 }
explorer.exe $f
Look warning 10; Click 298 224; Look more-info 3; Click 590 551; Look run-anyway 8
Look installer-2 15; Look installer-3 30; Look installer-4 40
Get-ChildItem "$env:LOCALAPPDATA\Programs", "$env:LOCALAPPDATA" -ErrorAction 0 | ? Name -match 'Muse' | Out-String | Write-Host
Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\* -ErrorAction 0 | Select DisplayName, DisplayVersion, InstallLocation | Out-String | Write-Host
Get-Process | ? ProcessName -match 'muse|scrapper' | Select ProcessName, Path | Out-String | Write-Host
exit 0
