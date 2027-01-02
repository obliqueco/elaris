; SPDX-License-Identifier: GPL-3.0-only
[Setup]
AppId=org.elarisbrowser.Elaris
AppName=Elaris
AppPublisher=Elaris
AppVersion={#Version}
VersionInfoVersion={#Version}.0
DefaultDirName={localappdata}\Programs\Elaris
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\bin\elaris.exe
SetupIconFile={#IconPath}
OutputDir={#Output}
OutputBaseFilename=Elaris-{#Version}-windows-x64
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{userprograms}\Elaris"; Filename: "{app}\bin\elaris.exe"; WorkingDir: "{app}\bin"

[Run]
Filename: "{app}\bin\elaris.exe"; Description: "Launch Elaris"; Flags: postinstall nowait skipifsilent
