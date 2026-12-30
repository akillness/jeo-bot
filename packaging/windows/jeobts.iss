; Per-user Windows installer (no administrator rights): jbs.exe plus jb and jeobts, added to PATH.
;
;   ISCC.exe /DAppVersion=0.0.4 /DBinDir=C:\path\to\dist packaging\windows\jeobts.iss
;
; BinDir holds jbs-win32-x64.exe and jbs-win32-arm64.exe. The result is written there too.

[Setup]
AppId=io.github.akillness.jeobts
AppName=JeoBts
AppVersion={#AppVersion}
AppPublisher=akillness
AppPublisherURL=https://github.com/akillness/jeo-bot
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\JeoBts
DisableProgramGroupPage=yes
DisableDirPage=yes
ArchitecturesAllowed=x64compatible or arm64
ArchitecturesInstallIn64BitMode=x64compatible or arm64
ChangesEnvironment=yes
UninstallDisplayName=JeoBts
UninstallDisplayIcon={app}\jbs.exe
OutputDir={#BinDir}
OutputBaseFilename=jeobts-windows-setup
WizardStyle=modern

[Files]
Source: "{#BinDir}\jbs-win32-arm64.exe"; DestDir: "{app}"; DestName: "jbs.exe"; Flags: ignoreversion; Check: OnArm64
Source: "{#BinDir}\jbs-win32-x64.exe"; DestDir: "{app}"; DestName: "jbs.exe"; Flags: ignoreversion; Check: not OnArm64
Source: "jb.cmd"; DestDir: "{app}"; Flags: ignoreversion
Source: "jb.cmd"; DestDir: "{app}"; DestName: "jeobts.cmd"; Flags: ignoreversion

[Code]
const
  EnvironmentKey = 'Environment';

function OnArm64: Boolean;
begin
  Result := IsArm64;
end;

function UserPath: String;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, EnvironmentKey, 'Path', Result) then
    Result := '';
end;

{ Position of Dir as a whole entry of the PATH list, or 0. }
function PathPosition(Dir, Path: String): Integer;
begin
  Result := Pos(';' + Lowercase(Dir) + ';', ';' + Lowercase(Path) + ';');
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Dir, Path: String;
begin
  if CurStep <> ssPostInstall then
    exit;
  Dir := ExpandConstant('{app}');
  Path := UserPath;
  if PathPosition(Dir, Path) > 0 then
    exit;
  if (Path <> '') and (Path[Length(Path)] <> ';') then
    Path := Path + ';';
  RegWriteExpandStringValue(HKEY_CURRENT_USER, EnvironmentKey, 'Path', Path + Dir);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Dir, Path: String;
  Position: Integer;
begin
  if CurUninstallStep <> usPostUninstall then
    exit;
  Dir := ExpandConstant('{app}');
  Path := UserPath;
  Position := PathPosition(Dir, Path);
  if Position = 0 then
    exit;
  { Remove the entry and one neighbouring separator. }
  Delete(Path, Position, Length(Dir) + 1);
  if (Path <> '') and (Path[Length(Path)] = ';') then
    Delete(Path, Length(Path), 1);
  RegWriteExpandStringValue(HKEY_CURRENT_USER, EnvironmentKey, 'Path', Path);
end;
