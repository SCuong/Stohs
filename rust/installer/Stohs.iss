[Setup]
AppId=SCuong.Stohs
AppName=Stohs
AppVersion={#StohsVersion}
AppPublisher=Stohs contributors
AppPublisherURL=https://github.com/SCuong/Stohs
AppSupportURL=https://github.com/SCuong/Stohs/issues
AppUpdatesURL=https://github.com/SCuong/Stohs/releases/latest
DefaultDirName={localappdata}\Programs\Stohs
DefaultGroupName=Stohs
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=Stohs-{#StohsVersion}-setup-x64
SetupIconFile=..\assets\icons\stohs.ico
UninstallDisplayIcon={app}\Stohs.exe
Compression=lzma2
SolidCompression=yes
CloseApplications=no

[Files]
Source: "{#PackageDir}\Stohs.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\NOTICE.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\PRIVACY.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\SOURCE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PackageDir}\Licenses\*"; DestDir: "{app}\Licenses"; Flags: ignoreversion recursesubdirs
Source: "{#PackageDir}\Notices\*"; DestDir: "{app}\Notices"; Flags: ignoreversion recursesubdirs
Source: "{#InnoLicense}"; DestDir: "{app}\Notices"; DestName: "Inno-Setup-license.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Stohs"; Filename: "{app}\Stohs.exe"; WorkingDir: "{app}"

[Run]
Filename: "{app}\Stohs.exe"; Description: "Open Stohs"; Flags: nowait postinstall skipifsilent unchecked

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  CloseStohs = 'Exit Stohs from its notification area icon and try again.';

function InstalledExeAvailable: Boolean;
var
  Exe: String;
  Stream: TFileStream;
begin
  Exe := ExpandConstant('{app}\Stohs.exe');
  Result := not FileExists(Exe);
  if not Result then begin
    try
      Stream := TFileStream.Create(Exe, fmOpenReadWrite or fmShareExclusive);
      Stream.Free;
      Result := True;
    except
      Log('Stohs.exe is in use or cannot be written.');
    end;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not InstalledExeAvailable then
    Result := CloseStohs;
end;

function InitializeUninstall: Boolean;
begin
  Result := InstalledExeAvailable;
  if not Result then
    SuppressibleMsgBox(CloseStohs, mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Command: String;
  Exe: String;
begin
  if Step = usPostUninstall then begin
    Exe := ExpandConstant('{app}\Stohs.exe');
    if not FileExists(Exe) and RegQueryStringValue(HKCU, RunKey, 'Stohs', Command) then
      if CompareText(Command, '"' + Exe + '" -silent') = 0 then
        if not RegDeleteValue(HKCU, RunKey, 'Stohs') then
          Log('Could not remove the sign-in entry for this installation.');
  end;
end;
