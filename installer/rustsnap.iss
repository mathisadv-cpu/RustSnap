; Installateur de RustSnap (Inno Setup 6).
; À compiler après `cargo build --release` : ISCC.exe installer\rustsnap.iss

#define Exe "..\target\release\RustSnap.exe"
#define Version GetStringFileInfo(Exe, "ProductVersion")
#define UninstallKey "Software\Microsoft\Windows\CurrentVersion\Uninstall\RustSnap"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"

[Setup]
AppId=RustSnap
AppName=RustSnap
AppVersion={#Version}
AppVerName=RustSnap {#Version}
AppPublisher=mathisadv-cpu
AppPublisherURL=https://github.com/mathisadv-cpu/RustSnap
VersionInfoVersion={#Version}
; Installation par utilisateur : l'application doit pouvoir se mettre à jour sans droits
; administrateur. Ce dossier est aussi celui attendu par src/install.rs.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\RustSnap
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
; La désinstallation est assurée par `RustSnap.exe --uninstall`, comme pour l'exe seul.
Uninstallable=no
; L'instance en cours est fermée par PrepareToInstall.
CloseApplications=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SetupIconFile=..\assets\rustsnap.ico
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir=..\target\installer
OutputBaseFilename=RustSnap-Setup

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
; Même option, décochée d'office si l'utilisateur avait coupé le démarrage automatique.
Name: "autostart"; Description: "Lancer RustSnap au démarrage de Windows"; Check: not AutostartDeclined
Name: "autostartagain"; Description: "Lancer RustSnap au démarrage de Windows"; Flags: unchecked; Check: AutostartDeclined
Name: "desktopicon"; Description: "Créer un raccourci sur le Bureau"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\RustSnap"; Filename: "{app}\RustSnap.exe"; Comment: "Capture d'écran"
Name: "{userdesktop}\RustSnap"; Filename: "{app}\RustSnap.exe"; Comment: "Capture d'écran"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "{#RunKey}"; ValueType: string; ValueName: "RustSnap"; ValueData: """{app}\RustSnap.exe"" --background"; Tasks: autostart or autostartagain
Root: HKCU; Subkey: "{#RunKey}"; ValueType: none; ValueName: "RustSnap"; Flags: deletevalue; Tasks: not autostart and not autostartagain
Root: HKCU; Subkey: "{#UninstallKey}"; ValueType: string; ValueName: "DisplayName"; ValueData: "RustSnap"
Root: HKCU; Subkey: "{#UninstallKey}"; ValueType: string; ValueName: "DisplayVersion"; ValueData: "{#Version}"
Root: HKCU; Subkey: "{#UninstallKey}"; ValueType: string; ValueName: "DisplayIcon"; ValueData: "{app}\RustSnap.exe"
Root: HKCU; Subkey: "{#UninstallKey}"; ValueType: string; ValueName: "Publisher"; ValueData: "mathisadv-cpu"
Root: HKCU; Subkey: "{#UninstallKey}"; ValueType: string; ValueName: "InstallLocation"; ValueData: "{app}"
Root: HKCU; Subkey: "{#UninstallKey}"; ValueType: string; ValueName: "UninstallString"; ValueData: """{app}\RustSnap.exe"" --uninstall"

[Run]
Filename: "{app}\RustSnap.exe"; Parameters: "--installed"; Description: "Lancer RustSnap"; Flags: nowait postinstall

[Code]
const
  WM_CLOSE = $0010;

var
  Declined: Boolean;

function InitializeSetup: Boolean;
begin
  { Lu une seule fois, avant que l'installation ne modifie le registre. }
  Declined := RegKeyExists(HKCU, '{#UninstallKey}') and not RegValueExists(HKCU, '{#RunKey}', 'RustSnap');
  Result := True;
end;

function AutostartDeclined: Boolean;
begin
  Result := Declined;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Tries: Integer;
begin
  Result := '';
  Tries := 0;
  while FindWindowByClassName('RustSnapMain') <> 0 do
  begin
    if Tries = 50 then
    begin
      Result := 'RustSnap est encore ouvert. Quittez-le depuis son icône près de l''horloge, puis réessayez.';
      Exit;
    end;
    PostMessage(FindWindowByClassName('RustSnapMain'), WM_CLOSE, 0, 0);
    Sleep(200);
    Tries := Tries + 1;
  end;
  { La fenêtre disparaît juste avant la fin du processus. }
  if Tries > 0 then
    Sleep(500);
end;
