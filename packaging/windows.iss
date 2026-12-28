#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef Source
  #define Source "..\target\release\rustydownload.exe"
#endif

[Setup]
AppId={{6F1C2B7E-4A3D-4E8B-9C51-2D7A8E0B4F63}
AppName=rustydownload
AppVersion={#Version}
AppPublisher=rustydownload
AppPublisherURL=https://github.com/bolindsey750-arch/rustydownload
AppSupportURL=https://github.com/bolindsey750-arch/rustydownload/issues
AppUpdatesURL=https://github.com/bolindsey750-arch/rustydownload/releases
DefaultDirName={autopf}\rustydownload
DefaultGroupName=rustydownload
DisableProgramGroupPage=yes
DisableDirPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=rustydownload-windows-x64-setup
SetupIconFile=icon.ico
UninstallDisplayIcon={app}\rustydownload.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=force

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"

[Files]
Source: "{#Source}"; DestDir: "{app}"; DestName: "rustydownload.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"
Source: "..\LICENSE-LUCIDE"; DestDir: "{app}"; DestName: "LICENSE-LUCIDE.txt"

[Icons]
Name: "{autoprograms}\rustydownload"; Filename: "{app}\rustydownload.exe"
Name: "{autodesktop}\rustydownload"; Filename: "{app}\rustydownload.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\rustydownload.exe"; Description: "Launch rustydownload"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM rustydownload.exe"; Flags: runhidden; RunOnceId: "StopApp"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "rustydownload"; Flags: uninsdeletevalue dontcreatekey
