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
; While it is there the program that writes captions starts nothing of the app.
SetupMutex=MuseLensInstaller
UninstallDisplayIcon={app}\MuseLens.exe
DisableProgramGroupPage=yes
; The app opens by itself. A last page that nobody closes would keep the mutex above, and no
; caption would be written.
DisableFinishedPage=yes
; New terminals find `muselens`.
ChangesEnvironment=yes
ShowLanguageDialog=no

; English, or Korean on a Windows that is in Korean. An app that is there keeps the language it was
; installed with. An older compiler brings no Korean words of the wizard, and all stays English.
#define Korean AddBackslash(CompilerPath) + "Languages\Korean.isl"
[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
#if FileExists(Korean)
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"
#endif

[CustomMessages]
NewerIsHere=A newer {#ProductName} is on this computer already, so nothing was installed. Keep using the app that is there.
StillEnding=The {#ProductName} app has not ended yet. Quit it, then install again.
StillOpen={#ProductName} is still open. Quit it with its icon at the right end of the taskbar, then install again.
UnknownVersion=The version of the {#ProductName} on this computer could not be read, so nothing was installed. Remove that app in the Windows settings, then install again.
StillOpenToRemove={#ProductName} is still open. Quit it with its icon at the right end of the taskbar, then remove it again.
#if FileExists(Korean)
ko.NewerIsHere=이 컴퓨터에 더 새로운 {#ProductName}가 있어 설치하지 않았습니다. 지금 있는 앱을 그대로 쓰시면 됩니다.
ko.StillEnding={#ProductName} 앱이 아직 끝나지 않았습니다. 앱을 끝낸 뒤 다시 설치해 주세요.
ko.StillOpen={#ProductName}가 아직 켜져 있습니다. 작업 표시줄 오른쪽의 {#ProductName} 아이콘에서 앱을 끝낸 뒤 다시 설치해 주세요.
ko.UnknownVersion=이 컴퓨터에 있는 {#ProductName}의 버전을 알 수 없어 설치하지 않았습니다. Windows 설정에서 그 앱을 제거한 뒤 다시 설치해 주세요.
ko.StillOpenToRemove={#ProductName}가 아직 켜져 있습니다. 작업 표시줄 오른쪽의 {#ProductName} 아이콘에서 앱을 끝낸 뒤 다시 제거해 주세요.
#endif

[InstallDelete]
; What the version before left would otherwise stay beside the new files.
Type: filesandordirs; Name: "{app}\resources"
Type: filesandordirs; Name: "{app}\locales"

[UninstallRun]
; Windows no longer starts the program that writes captions. Its folder stays with the other data.
Filename: "{app}\resources\helpers\muselens-engine.exe"; Parameters: "caption-home ""{localappdata}\MuseLens"" forget"; Flags: runhidden; RunOnceId: "Captions"

[UninstallDelete]
Type: files; Name: "{app}\muselens.exe.old*"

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
; The app itself asks Windows to begin it with the computer, in the name of its AppUserModelID.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "kr.co.neostation.MuseLens"; Flags: uninsdeletevalue dontcreatekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"; ValueType: none; ValueName: "kr.co.neostation.MuseLens"; Flags: uninsdeletevalue dontcreatekey
; A terminal finds the command line. Also after an update of an app that was installed without this.
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{code:PathWithCommandLine}"; Flags: preservestringtype; Check: MissingInPath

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
  PidText := ExpandConstant('{param:MUSELENSPID|}');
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

function RunningOwner: Boolean;
var
  Locator, Service, Processes: Variant;
begin
  Result := True;
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\CIMV2');
    Processes := Service.ExecQuery('SELECT ProcessId FROM Win32_Process WHERE Name = ''MuseLens.exe'' OR Name = ''muselens-engine.exe'' OR Name = ''muselens-processor.exe''');
    Result := Processes.Count > 0;
  except
    { Ownership uncertainty fails closed; never terminate another process. }
  end;
end;

{ The program that writes captions looks for a person in one photo after another. That ends soon. }
function NoRunningOwners: Boolean;
var
  Second: Integer;
begin
  for Second := 1 to 40 do begin
    Result := not RunningOwner;
    if Result then exit;
    Sleep(1000);
  end;
end;

{ A command line that is still open keeps its file, which would stop the installation. Windows lets
  a running program be moved. A later installation removes it. }
procedure MoveCommandLine;
var
  Number: Integer;
  Aside: String;
begin
  for Number := 1 to 9 do begin
    Aside := ExpandConstant('{app}\muselens.exe.old');
    if Number > 1 then Aside := Aside + IntToStr(Number);
    DeleteFile(Aside);
    if not FileExists(Aside) and RenameFile(ExpandConstant('{app}\resources\helpers\muselens.exe'), Aside) then exit;
  end;
end;

function CommandLineFolder: String;
begin
  Result := ExpandConstant('{app}\resources\helpers');
end;

function UserPath: String;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Result) then Result := '';
end;

{ The Path of this user without the folder of the command line. All else stays as it is written. }
function PathWithout(Path: String): String;
var
  Rest, Entry: String;
  Mark: Integer;
  First: Boolean;
begin
  Result := '';
  Rest := Path;
  First := True;
  repeat
    Mark := Pos(';', Rest);
    if Mark = 0 then begin
      Entry := Rest;
      Rest := '';
    end else begin
      Entry := Copy(Rest, 1, Mark - 1);
      Delete(Rest, 1, Mark);
    end;
    if CompareText(RemoveBackslash(Entry), CommandLineFolder) <> 0 then begin
      if not First then Result := Result + ';';
      Result := Result + Entry;
      First := False;
    end;
  until Mark = 0;
end;

function InPath: Boolean;
begin
  Result := PathWithout(UserPath) <> UserPath;
end;

{ A Path that is there but cannot be read stays as it is. }
function MissingInPath: Boolean;
begin
  Result := not InPath and ((UserPath <> '') or not RegValueExists(HKCU, 'Environment', 'Path'));
end;

function PathWithCommandLine(Unused: String): String;
begin
  Result := UserPath;
  if (Result <> '') and (Result[Length(Result)] <> ';') then Result := Result + ';';
  Result := Result + CommandLineFolder;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  InstalledBuild: Cardinal;
  Installed, Ours: Int64;
begin
  Result := '';
  if not OwnerExited then begin
    Result := CustomMessage('StillEnding');
    exit;
  end;
  if not NoRunningOwners then begin
    Result := CustomMessage('StillOpen');
    exit;
  end;
  if RegQueryDWordValue(HKCU, 'Software\MuseLens', 'Build', InstalledBuild) then begin
    if InstalledBuild > {#WindowsBuild} then
      Result := CustomMessage('NewerIsHere');
  { Without the entry the program itself tells its version, and this installation writes the entry again. }
  end else if GetPackedVersion(ExpandConstant('{app}\MuseLens.exe'), Installed) and StrToVersion('{#WindowsVersion}', Ours) then begin
    if ComparePackedVersion(Installed, Ours) > 0 then Result := CustomMessage('NewerIsHere');
  end else if FileExists(ExpandConstant('{app}\MuseLens.exe')) then
    Result := CustomMessage('UnknownVersion');
  if Result <> '' then exit;
  MoveCommandLine;
end;

function InitializeUninstall: Boolean;
begin
  Result := NoRunningOwners;
  if not Result then MsgBox(CustomMessage('StillOpenToRemove'), mbError, MB_OK);
end;

{ Writing keeps the kind of the value that is there. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if (CurUninstallStep <> usPostUninstall) or not InPath then exit;
  if PathWithout(UserPath) = '' then
    RegDeleteValue(HKCU, 'Environment', 'Path')
  else
    RegWriteStringValue(HKCU, 'Environment', 'Path', PathWithout(UserPath));
end;
