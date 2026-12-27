; Windows installer for Relay (Inno Setup 6). `scripts\build-installer.ps1`
; builds target\installer\relay-setup-<version>.exe from the release build.
; Per user, no administrator. Adapted from helda's installer script.
;
; Uninstalling removes the program only. Workspaces (.relay folders), history
; and settings (%LOCALAPPDATA%\Relay) and stored secrets are the user's and stay.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Root
  #define Root ".."
#endif
#if !FileExists(Root + "\target\release\relay.exe")
  #error target\release\relay.exe is missing: run "cargo build --release -p relay-desktop" first
#endif

[Setup]
AppId={{C59E4214-1905-4A0E-8A90-A9934C2021F5}
AppName=Relay
AppVersion={#AppVersion}
AppVerName=Relay {#AppVersion}
AppPublisher=Relay
VersionInfoVersion={#AppVersion}
VersionInfoDescription=Relay setup
DefaultDirName={localappdata}\Programs\Relay
DisableDirPage=auto
DefaultGroupName=Relay
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#Root}\target\installer
OutputBaseFilename=relay-setup-{#AppVersion}
SetupIconFile={#Root}\assets\app-icon\relay.ico
UninstallDisplayIcon={app}\relay.exe
UninstallDisplayName=Relay
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; Relay must be closed to be replaced; setup offers to close it.
CloseApplications=yes
RestartApplications=no
ChangesEnvironment=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[CustomMessages]
en.PathTask=Add Relay to PATH (to run "relay" from a terminal)
es.PathTask=Agregar Relay al PATH (para usar "relay" en la terminal)
en.Extra=Options:
es.Extra=Opciones:
en.ShortcutComment=Native API client
es.ShortcutComment=Cliente de API nativo

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "path"; Description: "{cm:PathTask}"; GroupDescription: "{cm:Extra}"; Flags: unchecked

[Files]
Source: "{#Root}\target\release\relay.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\vendor\README.md"; DestDir: "{app}"; DestName: "THIRD-PARTY.md"; Flags: ignoreversion
Source: "{#Root}\vendor\gpui-kit\LICENSE-APACHE"; DestDir: "{app}\licenses"; DestName: "gpui-base-LICENSE-APACHE.txt"; Flags: ignoreversion
Source: "{#Root}\assets\fonts\OFL.txt"; DestDir: "{app}\licenses"; DestName: "Geist-OFL.txt"; Flags: ignoreversion
Source: "{#Root}\assets\fonts\OFL-JetBrainsMono.txt"; DestDir: "{app}\licenses"; DestName: "JetBrainsMono-OFL.txt"; Flags: ignoreversion
Source: "{#Root}\assets\icons\LICENSE-lucide.txt"; DestDir: "{app}\licenses"; DestName: "Lucide-LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Relay"; Filename: "{app}\relay.exe"; WorkingDir: "{%USERPROFILE}"; Comment: "{cm:ShortcutComment}"
Name: "{userdesktop}\Relay"; Filename: "{app}\relay.exe"; WorkingDir: "{%USERPROFILE}"; Tasks: desktopicon

[Run]
Filename: "{app}\relay.exe"; Description: "{cm:LaunchProgram,Relay}"; WorkingDir: "{%USERPROFILE}"; Flags: nowait postinstall skipifsilent

[Code]
const
  EnvKey = 'Environment';

function SameDir(A, B: String): Boolean;
begin
  Result := CompareText(RemoveBackslashUnlessRoot(Trim(A)), RemoveBackslashUnlessRoot(Trim(B))) = 0;
end;

{ The user's PATH without the given folder (other entries kept as written). }
function PathWithout(Path, Dir: String): String;
var
  Rest, Item: String;
  P: Integer;
begin
  Result := '';
  Rest := Path;
  while Rest <> '' do
  begin
    P := Pos(';', Rest);
    if P = 0 then
    begin
      Item := Rest;
      Rest := '';
    end else
    begin
      Item := Copy(Rest, 1, P - 1);
      Delete(Rest, 1, P);
    end;
    if (Trim(Item) <> '') and not SameDir(Item, Dir) then
    begin
      if Result <> '' then
        Result := Result + ';';
      Result := Result + Item;
    end;
  end;
end;

function PathHas(Path, Dir: String): Boolean;
begin
  Result := PathWithout(Path, Dir) <> PathWithout(Path, '');
end;

procedure AddToPath(Dir: String);
var
  Path: String;
begin
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Path) then
    Path := '';
  if PathHas(Path, Dir) then
    Exit;
  if (Path <> '') and (Copy(Path, Length(Path), 1) <> ';') then
    Path := Path + ';';
  { REG_EXPAND_SZ keeps %VARIABLES% other entries use. }
  RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Path + Dir);
end;

procedure RemoveFromPath(Dir: String);
var
  Path: String;
begin
  if RegQueryStringValue(HKCU, EnvKey, 'Path', Path) and PathHas(Path, Dir) then
    RegWriteExpandStringValue(HKCU, EnvKey, 'Path', PathWithout(Path, Dir));
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('path') then
    AddToPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
