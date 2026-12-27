#define AppVersion "0.1.0"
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
Name: "{userstartup}\Knob"; Filename: "{app}\knob.exe"; Parameters: "--background"; WorkingDir: "{app}"; Tasks: startup

[InstallDelete]
Type: files; Name: "{userstartup}\Knob.lnk"; Tasks: not startup

[Run]
Filename: "{app}\knob.exe"; Description: "Open Knob"; Flags: nowait postinstall skipifsilent
