#define AppVersion "0.2.1"
#define Target "x86_64-pc-windows-msvc"

[Setup]
AppId=Knob.AudioController
AppName=Knob
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Knob
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
AppMutex=Local\Knob.AudioController
CloseApplications=no
SetupIconFile=..\assets\knob.ico
UninstallDisplayIcon={app}\knob.exe
OutputDir=..\target\installer
OutputBaseFilename=Knob-Setup-Windows-x64
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: startup; Description: "Start Knob at Windows sign-in"; Flags: unchecked

[Files]
Source: "..\target\{#Target}\release\knob.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Knob"; Filename: "{app}\knob.exe"; WorkingDir: "{app}"
[Run]
Filename: "{app}\knob.exe"; Description: "Open Knob"; Flags: nowait postinstall skipifsilent

[Code]
procedure ConfigureStartup(Enable: Boolean; Uninstalling: Boolean);
var
  Action: String;
  ResultCode: Integer;
  Exe: String;
begin
  Exe := ExpandConstant('{app}\knob.exe');
  if Uninstalling and not FileExists(Exe) then
    exit;
  if Enable then
    Action := '--enable-startup'
  else
    Action := '--disable-startup';
  if not Exec(Exe, Action, ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, ResultCode)
      or (ResultCode <> 0) then
    RaiseException('Knob could not update the current user''s startup registration.');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    ConfigureStartup(WizardIsTaskSelected('startup'), False);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    ConfigureStartup(False, True);
end;
