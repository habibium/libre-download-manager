; Built by scripts/windows/package.mjs, which passes in:
;   Version  such as 1.2.3 or 1.2.3-beta.4
;   Arch     x64 or arm64
;   Stage    absolute path of the staging folder, see docs/windows-installer.md
;   Output   absolute path of the folder for the installer

#ifndef Version
  #error Run scripts/windows/package.mjs instead
#endif

#define Name "Libre Download Manager"
; Also in crates/ldm-windows/src/lib.rs.
#define AppUserModelId "io.github.habibium.LibreDownloadManager"
#define App "LibreDownloadManager.exe"
#define HasApp FileExists(Stage + "\app\" + App)
#define TorrentId "LibreDownloadManager.Torrent"
#define MagnetId "LibreDownloadManager.Magnet"
#define Capabilities "Software\LibreDownloadManager\Capabilities"
#define Homepage "https://github.com/habibium/libre-download-manager"

[Setup]
AppId={#AppUserModelId}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name}
AppPublisher={#Name}
AppPublisherURL={#Homepage}
AppSupportURL={#Homepage}/issues
VersionInfoVersion={#Copy(Version, 1, Pos("-", Version + "-") - 1)}
VersionInfoDescription={#Name} Setup
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#Name}
DisableProgramGroupPage=yes
; Windows 10 2004, the oldest that the app supports.
MinVersion=10.0.19041
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
WizardStyle=modern dynamic
SetupIconFile=icon.ico
WizardImageFile=wizard.png
WizardSmallImageFile=..\..\extension\icons\icon-128.png
UninstallDisplayName={#Name}
UninstallDisplayIcon={app}\{#HasApp ? App : "ldmd.exe"}
OutputDir={#Output}
OutputBaseFilename=LibreDownloadManager-{#Version}-{#Arch}-setup
Compression=lzma2/max
SolidCompression=yes
ChangesEnvironment=yes
ChangesAssociations=yes
; Programs that Setup starts inherit it. An engine could then no longer save to a download
; folder that the user has moved with a junction. Without administrator rights there is
; nothing it could protect.
RedirectionGuard=no
#ifdef Sign
SignTool=ldm
SignedUninstaller=yes
#endif

[Tasks]
Name: path; Description: "Make the &ldm command available in terminals"
#if HasApp
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
; Two entries of which one is shown, because only the flags decide what is selected at first, also
; without a window. The answer given last time applies again.
Name: torrents; Description: "Open &magnet links and torrent files with this app"; Check: not OthersOpenTorrents
Name: torrentsinstead; Description: "Open &magnet links and torrent files with this app instead of the current one"; Flags: unchecked; Check: OthersOpenTorrents
#endif

[Files]
Source: "{#Stage}\app\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
#define FileHandle
#define FileFound
#sub Prerequisite
Source: "{#Stage}\prerequisites\{#FindGetFileName(FileHandle)}"; Flags: dontcopy
#endsub
#for {FileHandle = FileFound = FindFirst(Stage + "\prerequisites\*", 0); FileFound; FileFound = FindNext(FileHandle)} Prerequisite

#if HasApp
[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\{#App}"; AppUserModelID: "{#AppUserModelId}"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\{#App}"; AppUserModelID: "{#AppUserModelId}"; Tasks: desktopicon
#endif

[Registry]
; Written by the engine when it shows its first notification.
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\{#AppUserModelId}"; Flags: dontcreatekey uninsdeletekey
; Written by the engine when the user wants it to start at login.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Libre Download Manager"; Flags: dontcreatekey uninsdeletevalue
#if HasApp
#define Torrents "Tasks: torrents torrentsinstead"
Root: HKCU; Subkey: "Software\Classes\{#TorrentId}"; ValueType: string; ValueData: "Torrent file"; Flags: uninsdeletekey; {#Torrents}
Root: HKCU; Subkey: "Software\Classes\{#TorrentId}\DefaultIcon"; ValueType: string; ValueData: "{app}\{#App},0"; {#Torrents}
Root: HKCU; Subkey: "Software\Classes\{#TorrentId}\shell\open\command"; ValueType: string; ValueData: """{app}\{#App}"" ""%1"""; {#Torrents}
Root: HKCU; Subkey: "Software\Classes\.torrent\OpenWithProgids"; ValueType: string; ValueName: "{#TorrentId}"; Flags: uninsdeletevalue uninsdeletekeyifempty; {#Torrents}
Root: HKCU; Subkey: "Software\Classes\{#MagnetId}"; ValueType: string; ValueData: "Magnet link"; Flags: uninsdeletekey; {#Torrents}
Root: HKCU; Subkey: "Software\Classes\{#MagnetId}"; ValueType: string; ValueName: "URL Protocol"; {#Torrents}
Root: HKCU; Subkey: "Software\Classes\{#MagnetId}\DefaultIcon"; ValueType: string; ValueData: "{app}\{#App},0"; {#Torrents}
Root: HKCU; Subkey: "Software\Classes\{#MagnetId}\shell\open\command"; ValueType: string; ValueData: """{app}\{#App}"" ""%1"""; {#Torrents}
; Lists the app in the settings of Windows, under "Default apps".
Root: HKCU; Subkey: "Software\LibreDownloadManager"; Flags: uninsdeletekey; {#Torrents}
Root: HKCU; Subkey: "{#Capabilities}"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#Name}"; {#Torrents}
Root: HKCU; Subkey: "{#Capabilities}"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Downloads files and torrents"; {#Torrents}
Root: HKCU; Subkey: "{#Capabilities}\FileAssociations"; ValueType: string; ValueName: ".torrent"; ValueData: "{#TorrentId}"; {#Torrents}
Root: HKCU; Subkey: "{#Capabilities}\URLAssociations"; ValueType: string; ValueName: "magnet"; ValueData: "{#MagnetId}"; {#Torrents}
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{#Name}"; ValueData: "{#Capabilities}"; Flags: uninsdeletevalue; {#Torrents}
; Makes it the default where the user has not chosen a program. RemoveDefaults takes these back,
; because another program may have replaced them meanwhile.
Root: HKCU; Subkey: "Software\Classes\.torrent"; ValueType: string; ValueData: "{#TorrentId}"; {#Torrents}
Root: HKCU; Subkey: "Software\Classes\magnet"; ValueType: string; ValueData: "URL:Magnet link"; {#Torrents}
Root: HKCU; Subkey: "Software\Classes\magnet"; ValueType: string; ValueName: "URL Protocol"; {#Torrents}
Root: HKCU; Subkey: "Software\Classes\magnet\DefaultIcon"; ValueType: string; ValueData: "{app}\{#App},0"; {#Torrents}
Root: HKCU; Subkey: "Software\Classes\magnet\shell\open\command"; ValueType: string; ValueData: """{app}\{#App}"" ""%1"""; {#Torrents}
#endif

[Run]
#if HasApp
Filename: "{app}\{#App}"; Description: "{cm:LaunchProgram,{#Name}}"; Flags: nowait postinstall skipifsilent
#endif
Filename: "{app}\extension"; Description: "Show the folder of the browser extension"; Flags: shellexec nowait postinstall skipifsilent unchecked

[Code]
const
  NewParagraph = #13#10#13#10;
  EnvironmentKey = 'Environment';
  SuccessWithRestart = 3010;
  Classes = 'Software\Classes\';
  FileChoice = 'Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.torrent\UserChoice';
  LinkChoice = 'Software\Microsoft\Windows\Shell\Associations\UrlAssociations\magnet\UserChoice';

var
  EngineWasRunning: Boolean;

#if HasApp
{ Classes of the user come before those of the computer. }
function ClassValue(const Name: String): String;
begin
  if not RegQueryStringValue(HKCU, Classes + Name, '', Result) then
    RegQueryStringValue(HKLM, Classes + Name, '', Result);
end;

{ Entries of programs that are no longer installed do not count. Apps from the store have no command. }
function IsOther(const Id: String): Boolean;
begin
  Result := (RegKeyExists(HKCU, Classes + Id) or RegKeyExists(HKLM, Classes + Id))
    and (Pos(Lowercase('{#App}'), Lowercase(ClassValue(Id + '\shell\open\command'))) = 0);
end;

{ What the user has chosen comes before what programs have registered. }
function OthersOpenTorrents: Boolean;
var
  Id: String;
begin
  if not RegQueryStringValue(HKCU, FileChoice, 'ProgId', Id) then
    Id := ClassValue('.torrent');
  Result := (Id <> '') and IsOther(Id);
  if not RegQueryStringValue(HKCU, LinkChoice, 'ProgId', Id) then
    Id := 'magnet';
  Result := Result or IsOther(Id);
end;

procedure RemoveDefaults;
begin
  if ClassValue('.torrent') = '{#TorrentId}' then
    RegDeleteValue(HKCU, Classes + '.torrent', '');
  RegDeleteKeyIfEmpty(HKCU, Classes + '.torrent');
  if Pos(Lowercase('{#App}'), Lowercase(ClassValue('magnet\shell\open\command'))) > 0 then
    RegDeleteKeyIncludingSubkeys(HKCU, Classes + 'magnet');
end;
#endif

{ Console programs would flash up without SW_HIDE. }
function RunHidden(const FileName, Parameters: String): Boolean;
var
  Code: Integer;
begin
  Result := Exec(ExpandConstant('{app}\') + FileName, Parameters, '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
  if not Result then
    Log(Format('%s %s failed: %s', [FileName, Parameters, SysErrorMessage(Code)]));
end;

{ Returns once the process has ended. Running downloads continue the next time it starts. }
function StopEngine: Boolean;
var
  Code: Integer;
  Output: TExecOutput;
begin
  Result := True;
  if not FileExists(ExpandConstant('{app}\ldm.exe')) then
    exit;
  Result := ExecAndCaptureOutput(ExpandConstant('{app}\ldm.exe'), 'stop', '', SW_HIDE, ewWaitUntilTerminated, Code, Output)
    and (Code = 0);
  if GetArrayLength(Output.StdOut) > 0 then begin
    Log(Output.StdOut[0]);
    EngineWasRunning := Pos('Stopped', Output.StdOut[0]) = 1;
  end;
end;

function InstallPrerequisite(const Name, Parameters: String): String;
var
  Code: Integer;
begin
  ExtractTemporaryFile(Name);
  if not Exec(ExpandConstant('{tmp}\') + Name, Parameters, '', SW_HIDE, ewWaitUntilTerminated, Code) then
    Result := Format('%s could not be started: %s', [Name, SysErrorMessage(Code)])
  else if (Code <> 0) and (Code <> SuccessWithRestart) then
    Result := Format('%s could not be installed (error %d, 0x%.8x)', [Name, Code, Code]);
end;

function InstallPrerequisites: String;
begin
#sub PrerequisiteCall
  #define Current FindGetFileName(FileHandle)
  #define Arguments Stage + "\prerequisites\" + Current + ".args"
  #define Parameters FileExists(Arguments) ? FileRead(FileOpen(Arguments)) : "--quiet"
  #if LowerCase(ExtractFileExt(Current)) == "exe"
  if Result = '' then
    Result := InstallPrerequisite('{#Current}', '{#StringChange(Parameters, "'", "''")}');
  #endif
#endsub
#for {FileHandle = FileFound = FindFirst(Stage + "\prerequisites\*", 0); FileFound; FileFound = FindNext(FileHandle)} PrerequisiteCall
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := InstallPrerequisites;
  if (Result = '') and not StopEngine then
    Result := 'The download engine of the installed version does not stop. Please close all programs that use it and try again.';
end;

function PathWithout(Path, Folder: String): String;
var
  Position: Integer;
begin
  Path := ';' + Path + ';';
  Position := Pos(';' + Lowercase(Folder) + ';', Lowercase(Path));
  while Position > 0 do begin
    Delete(Path, Position, Length(Folder) + 1);
    Position := Pos(';' + Lowercase(Folder) + ';', Lowercase(Path));
  end;
  Result := Copy(Path, 2, Length(Path) - 2);
end;

procedure ChangePath(Add: Boolean);
var
  Before, After, Folder: String;
begin
  Folder := ExpandConstant('{app}');
  RegQueryStringValue(HKCU, EnvironmentKey, 'Path', Before);
  After := Before;
  if not Add then
    After := PathWithout(Before, Folder)
  else if Pos(';' + Lowercase(Folder) + ';', ';' + Lowercase(Before) + ';') = 0 then begin
    if (After <> '') and (After[Length(After)] <> ';') then
      After := After + ';';
    After := After + Folder;
  end;
  if After = Before then
    exit;
  if After = '' then
    RegDeleteValue(HKCU, EnvironmentKey, 'Path')
  else if not RegWriteExpandStringValue(HKCU, EnvironmentKey, 'Path', After) then
    Log('The PATH could not be changed');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep <> ssPostInstall then
    exit;
  ChangePath(WizardIsTaskSelected('path'));
  if not RunHidden('ldm-native-host.exe', '--register') then
    SuppressibleMsgBox('The browsers could not be told about this program, so it cannot take over their downloads. Everything else works.', mbError, MB_OK, IDOK);
  { The new engine continues what the old one has left. }
  if EngineWasRunning then
    RunHidden('ldm.exe', 'list');
end;

procedure CurPageChanged(CurPageID: Integer);
var
  Added: Integer;
begin
  if CurPageID <> wpFinished then
    exit;
  WizardForm.FinishedLabel.Caption := WizardForm.FinishedLabel.Caption + NewParagraph +
    'To take over downloads from Chrome, Edge, Brave or Vivaldi, open the extensions page of the browser, switch on developer mode, click "Load unpacked" and select this folder:' +
    NewParagraph + ExpandConstant('{app}\extension')
#if HasApp
    + NewParagraph + 'The settings of the app explain this too, also for Firefox.'
#endif
  ;
  Added := WizardForm.FinishedLabel.AdjustHeight;
  WizardForm.RunList.Top := WizardForm.RunList.Top + Added;
  WizardForm.RunList.Height := WizardForm.RunList.Height - Added;
end;

{ Whether a program runs shows in that nobody else can write to its file. }
function IsRunning(const FileName: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if not FileExists(ExpandConstant('{app}\') + FileName) then
    exit;
  try
    Stream := TFileStream.Create(ExpandConstant('{app}\') + FileName, fmOpenReadWrite or fmShareExclusive);
    Stream.Free;
  except
    Result := True;
  end;
end;

{ Asks the app to close as if the user did. }
procedure CloseApp;
var
  Code, Attempt: Integer;
begin
  if not IsRunning('{#App}') then
    exit;
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM {#App}', '', SW_HIDE, ewWaitUntilTerminated, Code);
  for Attempt := 1 to 50 do
    if IsRunning('{#App}') then
      Sleep(100);
end;

function InitializeUninstall: Boolean;
begin
  Result := False;
  repeat
    CloseApp;
    if StopEngine and not IsRunning('{#App}') and not IsRunning('ldmd.exe') then
      Result := True;
  until Result or (SuppressibleMsgBox('{#Name} is still running. Please close it.', mbError, MB_RETRYCANCEL, IDCANCEL) = IDCANCEL);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  State: String;
begin
  if CurUninstallStep = usUninstall then begin
    RunHidden('ldm-native-host.exe', '--unregister');
    ChangePath(False);
  end;
#if HasApp
  { After Setup has taken back its own entries, so that empty keys can go. }
  if CurUninstallStep = usPostUninstall then
    RemoveDefaults;
#endif
  State := ExpandConstant('{localappdata}\libre-download-manager');
  if (CurUninstallStep = usPostUninstall) and DirExists(State) then
    if SuppressibleMsgBox('Also delete the settings and the list of downloads?' + NewParagraph +
        'Your downloaded files stay in any case. Unfinished downloads cannot be continued without the list.',
        mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
      DelTree(State, True, True, True);
end;
