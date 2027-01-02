; Per-user Windows desktop installer for the Flutter JeoBts app (no administrator rights).
; Distinct from the CLI installer at packaging\windows\jeobts.iss.
;
;   ISCC.exe /Qp /DAppVersion=0.0.7 /DVersionInfoVersion=0.0.7.4 ^
;     /DReleaseDir=C:\path\to\app\build\windows\x64\runner\Release ^
;     /DOutDir=C:\path\to\app\build\windows\dist ^
;     windows\installer\jeobts-app.iss

[Setup]
AppId=io.github.akillness.jeobts.app
AppName=JeoBts
AppVersion={#AppVersion}
VersionInfoVersion={#VersionInfoVersion}
AppPublisher=akillness
AppPublisherURL=https://akillness.github.io/jeobts/
AppSupportURL=https://github.com/akillness/jeoBts/issues
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\JeoBts App
DefaultGroupName=JeoBts
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\runner\resources\app_icon.ico
UninstallDisplayName=JeoBts Desktop
UninstallDisplayIcon={app}\JeoBts.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
ChangesEnvironment=no
OutputDir={#OutDir}
OutputBaseFilename=JeoBts-App-Setup-x64

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#ReleaseDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\JeoBts"; Filename: "{app}\JeoBts.exe"; IconFilename: "{app}\JeoBts.exe"
Name: "{autodesktop}\JeoBts"; Filename: "{app}\JeoBts.exe"; IconFilename: "{app}\JeoBts.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\JeoBts.exe"; Description: "{cm:LaunchProgram,JeoBts}"; Flags: nowait postinstall skipifsilent
