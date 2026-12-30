; Inno Setup script. Run from the repository root:
;   iscc /DAppVersion=0.1.0 packaging\windows.iss
#ifndef AppVersion
  #error Pass /DAppVersion=x.y.z
#endif

[Setup]
AppId=dev.anybrowser.any-browser
AppName=Any Browser
AppVersion={#AppVersion}
AppPublisher=Mauricio Ferraz
AppPublisherURL=https://github.com/mauriciofsnts/any-browser
SourceDir=..
OutputDir=dist
OutputBaseFilename=any-browser-windows-x86_64-setup
DefaultDirName={autopf}\Any Browser
DisableProgramGroupPage=yes
; Per-user install: no administrator password needed.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=assets\icons\any-browser.ico
UninstallDisplayIcon={app}\any-browser.ico
LicenseFile=LICENSE
WizardStyle=modern
Compression=lzma2
SolidCompression=yes

[Languages]
; The first one is used when the system is in neither language.
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "target\release\any-browser.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "assets\icons\any-browser.ico"; DestDir: "{app}"
Source: "LICENSE"; DestDir: "{app}"
Source: "assets\fonts\Inter-OFL.txt"; DestDir: "{app}"

[Icons]
Name: "{autoprograms}\Any Browser"; Filename: "{app}\any-browser.exe"; IconFilename: "{app}\any-browser.ico"
Name: "{autodesktop}\Any Browser"; Filename: "{app}\any-browser.exe"; IconFilename: "{app}\any-browser.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\any-browser.exe"; Description: "{cm:LaunchProgram,Any Browser}"; Flags: nowait postinstall skipifsilent
