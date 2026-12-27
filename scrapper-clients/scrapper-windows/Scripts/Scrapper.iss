; Personal per-user package. Application state is never included or removed.
#ifndef PackageRoot
  #error PackageRoot is required
#endif
#ifndef WindowsBuild
  #error WindowsBuild is required
#endif
#ifndef Revision
  #error Revision is required
#endif
#ifndef InstallerOutput
  #error InstallerOutput is required
#endif
#ifndef ProductVersion
  #error ProductVersion is required
#endif
#ifndef ProductName
  #error ProductName is required
#endif
#ifndef WindowsVersion
  #error WindowsVersion is required
#endif
[Setup]
AppId={{F2EC238A-BD01-4BC8-B108-6F12D5C0A078}
AppName={#ProductName}
AppVersion={#ProductVersion}
VersionInfoVersion={#WindowsVersion}
AppPublisher={#ProductName}
DefaultDirName={localappdata}\Programs\MuseLens
DisableDirPage=yes
UsePreviousAppDir=no
PrivilegesRequired=lowest
#ifdef Arm64
ArchitecturesAllowed=x64compatible arm64
#else
ArchitecturesAllowed=x64os
#endif
MinVersion=10.0.19041
OutputDir={#InstallerOutput}
OutputBaseFilename={#ProductName}-Windows-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
RestartApplications=no
AlwaysRestart=no
RestartIfNeededByRun=no
SetupMutex=MuseLensInstaller
UninstallDisplayIcon={app}\MuseLens.exe
DisableProgramGroupPage=yes

[InstallDelete]
; What the version before left would otherwise stay beside the new files.
Type: filesandordirs; Name: "{app}\resources"
Type: filesandordirs; Name: "{app}\locales"
; The names of earlier versions in the start menu.
Type: files; Name: "{userprograms}\Instagram Scrapper.lnk"
Type: files; Name: "{userprograms}\Scrapper.lnk"

[UninstallDelete]
Type: files; Name: "{app}\muselens.exe.old"

[Files]
Source: "{#PackageRoot}\x64\MuseLens-win32-x64\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs; Check: not IsArm64
#ifdef Arm64
Source: "{#PackageRoot}\arm64\MuseLens-win32-arm64\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs; Check: IsArm64
#endif

[Icons]
Name: "{userprograms}\{#ProductName}"; Filename: "{app}\MuseLens.exe"; Parameters: "--show"

[Run]
Filename: "{app}\MuseLens.exe"; Parameters: "--show"; Flags: nowait skipifsilent runasoriginaluser

[Registry]
Root: HKCU; Subkey: "Software\MuseLens"; ValueType: dword; ValueName: "Build"; ValueData: "{#WindowsBuild}"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\MuseLens"; ValueType: string; ValueName: "Revision"; ValueData: "{#Revision}"; Flags: uninsdeletevalue

[Code]
const
  Synchronize = $00100000;
  WaitObject0 = 0;
function OpenProcess(Access: LongWord; Inherit: Boolean; Pid: LongWord): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: LongWord): LongWord;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

function OwnerExited: Boolean;
var
  PidText: String;
  Pid: Integer;
  Handle: THandle;
begin
  Result := False;
  PidText := ExpandConstant('{param:SCRAPPERPID|}');
  if PidText = '' then begin Result := True; exit; end;
  Pid := StrToIntDef(PidText, 0);
  if Pid <= 0 then exit;
  Handle := OpenProcess(Synchronize, False, Pid);
  if Handle = 0 then begin
    Result := DLLGetLastError = 87; { An already exited PID is absent. }
    exit;
  end;
  try
    Result := WaitForSingleObject(Handle, 30000) = WaitObject0;
  finally
    CloseHandle(Handle);
  end;
end;

function NoRunningOwners: Boolean;
var
  Locator, Service, Processes: Variant;
begin
  Result := False;
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\CIMV2');
    Processes := Service.ExecQuery('SELECT ProcessId FROM Win32_Process WHERE Name = ''MuseLens.exe'' OR Name = ''Scrapper.exe'' OR Name = ''muselens-engine.exe'' OR Name = ''muselens-processor.exe'' OR Name = ''scrapper-client-engine.exe'' OR Name = ''scrapper-native-processor.exe''');
    Result := Processes.Count = 0;
  except
    { Ownership uncertainty fails closed; never terminate another process. }
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  InstalledBuild: Cardinal;
begin
  Result := '';
  if not OwnerExited then begin
    Result := '{#ProductName} has not exited cleanly. Close it and try again.';
    exit;
  end;
  if not NoRunningOwners then begin
    Result := 'A {#ProductName} application or helper is still running. Close it and try again.';
    exit;
  end;
  { The version before 0.00.13 has the other name. The app removes what it left once it works. }
  if RegQueryDWordValue(HKCU, 'Software\MuseLens', 'Build', InstalledBuild) or
     RegQueryDWordValue(HKCU, 'Software\InstagramScrapper', 'Build', InstalledBuild) then begin
    if InstalledBuild > {#WindowsBuild} then
      Result := 'A newer {#ProductName} build is installed. Downgrade refused.';
  end else if FileExists(ExpandConstant('{app}\MuseLens.exe')) then
    Result := 'The existing installation has no verified build identity. Installation refused.';
  if Result <> '' then exit;
  { A command line that is still open keeps its file, which would stop the installation.
    Windows lets a running program be moved, and the next installation removes it. }
  DeleteFile(ExpandConstant('{app}\muselens.exe.old'));
  RenameFile(ExpandConstant('{app}\resources\helpers\muselens.exe'), ExpandConstant('{app}\muselens.exe.old'));
end;

function InitializeUninstall: Boolean;
begin
  Result := NoRunningOwners;
  if not Result then MsgBox('Close {#ProductName} and its helpers before uninstalling.', mbError, MB_OK);
end;
