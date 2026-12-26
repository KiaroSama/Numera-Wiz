; Numera Wiz Windows Installer & Uninstaller (Inno Setup 6)
; Parameterized with /DMyVersion=<semver> /DMyArch=x64|arm64 /DMyStageDir=<path> /DMyOutDir=<path>

#ifndef MyVersion
  #define MyVersion "1.2.0"
#endif
#ifndef MyArch
  #define MyArch "x64"
#endif
#ifndef MyStageDir
  #define MyStageDir "..\..\dist\installer-stage"
#endif
#ifndef MyOutDir
  #define MyOutDir "..\..\dist"
#endif

#if MyArch == "arm64"
  #define ArchAllowed "arm64"
  #define Arch64Mode "arm64"
#else
  #define ArchAllowed "x64compatible"
  #define Arch64Mode "x64compatible"
#endif

[Setup]
AppId={{9B7E43A1-4F2C-4F1D-A7C2-89B2D3E1C4A7}
AppName=Numera Wiz
AppVersion={#MyVersion}
AppVerName=Numera Wiz {#MyVersion}
AppPublisher=KiaroSama
AppPublisherURL=https://github.com/KiaroSama/Numera-Wiz
AppSupportURL=https://github.com/KiaroSama/Numera-Wiz/issues
AppUpdatesURL=https://github.com/KiaroSama/Numera-Wiz/releases
DefaultDirName={autopf}\Numera Wiz
DefaultGroupName=Numera Wiz
AllowNoIcons=yes
LicenseFile=..\..\LICENSE
OutputDir={#MyOutDir}
OutputBaseFilename=Numera-Wiz-v{#MyVersion}-windows-{#MyArch}-setup
SetupIconFile=..\..\assets\branding\numera-wiz.ico
UninstallDisplayIcon={app}\Numera-Wiz.exe
UninstallDisplayName=Numera Wiz ({#MyArch})
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
WizardImageFile=wizard-sidebar.bmp
WizardSmallImageFile=wizard-small.bmp
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed={#ArchAllowed}
ArchitecturesInstallIn64BitMode={#Arch64Mode}
ChangesEnvironment=no
CloseApplications=yes
RestartApplications=no
VersionInfoVersion={#MyVersion}.0
VersionInfoCompany=KiaroSama
VersionInfoDescription=Numera Wiz Media Studio Installer
VersionInfoProductName=Numera Wiz
VersionInfoProductVersion={#MyVersion}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#MyStageDir}\bin\Numera-Wiz.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyStageDir}\bin\Numera-Wiz-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#MyStageDir}\components\ffmpeg.exe"; DestDir: "{app}\components"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#MyStageDir}\components\ffprobe.exe"; DestDir: "{app}\components"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\..\assets\branding\numera-wiz.ico"; DestDir: "{app}\assets\branding"; Flags: ignoreversion
Source: "..\..\assets\branding\numera-wiz-256.png"; DestDir: "{app}\assets\branding"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Numera Wiz"; Filename: "{app}\Numera-Wiz.exe"; IconFilename: "{app}\assets\branding\numera-wiz.ico"
Name: "{group}\Uninstall Numera Wiz"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Numera Wiz"; Filename: "{app}\Numera-Wiz.exe"; IconFilename: "{app}\assets\branding\numera-wiz.ico"; Tasks: desktopicon

[Run]
Filename: "{app}\Numera-Wiz.exe"; Description: "{cm:LaunchProgram,Numera Wiz}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: filesandordirs; Name: "{app}\components"
Type: filesandordirs; Name: "{app}\assets"
Type: dirifempty; Name: "{app}"

[Code]
function HasCommandLineSwitch(const SwitchName: String): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
  begin
    if CompareText(ParamStr(I), SwitchName) = 0 then
    begin
      Result := True;
      Exit;
    end;
  end;
end;

procedure RemoveDataDirIfPresent(const Path: String);
begin
  if DirExists(Path) then
    DelTree(Path, True, True, True);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  RemoveUserData: Boolean;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    RemoveUserData := HasCommandLineSwitch('/PURGEDATA');
    if (not RemoveUserData) and (not UninstallSilent) then
    begin
      RemoveUserData :=
        MsgBox(
          'Do you also want to delete Numera Wiz preferences, cache, and local workspace data?' + #13#10 +
          '(Your original video and audio files will not be touched.)',
          mbConfirmation,
          MB_YESNO or MB_DEFBUTTON2
        ) = IDYES;
    end;

    if RemoveUserData then
    begin
      RemoveDataDirIfPresent(ExpandConstant('{localappdata}\Numera Wiz'));
      RemoveDataDirIfPresent(ExpandConstant('{userappdata}\Numera Wiz'));
      RemoveDataDirIfPresent(ExpandConstant('{localappdata}\numera-wiz'));
      RemoveDataDirIfPresent(ExpandConstant('{userappdata}\numera-wiz'));
    end;

    RemoveDir(ExpandConstant('{app}'));
  end;
end;
