; The Windows installer. Built with Inno Setup:
;   ISCC /DVersion=0.4.0 /DBin=C:\path\sprocky.exe /DOut=C:\path\dist packaging\windows.iss
; Installs for the current user only, so no administrator prompt, and
; `sprocky update` can replace the program later.
[Setup]
AppId={{6C1B0E0A-52B7-4E0B-9A55-5F0C7A3D21C4}
AppName=SprockyCAD
AppVersion={#Version}
AppPublisher=SprockyCAD
AppPublisherURL=https://github.com/2904nando/SprockyCAD
DefaultDirName={autopf}\SprockyCAD
DefaultGroupName=SprockyCAD
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir={#Out}
OutputBaseFilename=SprockyCAD-windows-x64-setup
SetupIconFile=icon.ico
UninstallDisplayIcon={app}\sprocky.ico
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
ChangesEnvironment=yes
LicenseFile=..\LICENSE

[Tasks]
Name: "desktopicon"; Description: "Put a shortcut on the desktop"; Flags: unchecked
Name: "addtopath"; Description: "Make the 'sprocky' command available in terminals"

[Files]
Source: "{#Bin}"; DestDir: "{app}"; DestName: "sprocky.exe"; Flags: ignoreversion
Source: "icon.ico"; DestDir: "{app}"; DestName: "sprocky.ico"

[Icons]
Name: "{autoprograms}\SprockyCAD"; Filename: "{app}\sprocky.exe"; IconFilename: "{app}\sprocky.ico"
Name: "{autodesktop}\SprockyCAD"; Filename: "{app}\sprocky.exe"; IconFilename: "{app}\sprocky.ico"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: addtopath; Check: NotOnPath(ExpandConstant('{app}'))

[Run]
Filename: "{app}\sprocky.exe"; Description: "Open SprockyCAD"; Flags: nowait postinstall skipifsilent

[Code]
function NotOnPath(Dir: string): Boolean;
var
  Current: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', Current) then
    Current := '';
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Current) + ';') = 0;
end;
