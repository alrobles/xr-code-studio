; xr-code-studio + xr Per-User Windows Installer (Inno Setup 6)
; Zero administrator privileges required (PrivilegesRequired=lowest) for university labs.
; Default UI language: English, with Spanish optionally selectable.

#define MyAppName "xr-code-studio"
#define MyAppVersion "0.1.0"
#define MyAppPublisher "alrobles Factory"
#define MyAppURL "https://github.com/alrobles/xr-code-studio"
#define MyAppExeName "xrcs.exe"

[Setup]
AppId={{9F7C2D14-3B8E-4E49-9A56-7B8C1F42B901}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
DefaultDirName={localappdata}\Programs\xr-code-studio
DefaultGroupName={#MyAppName}
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=yes
ChangesAssociations=yes
OutputDir=..\..\dist
OutputBaseFilename=xrcs-setup-v{#MyAppVersion}-x64
LicenseFile=..\..\LICENSE
LanguageDetectionMethod=none
ShowLanguageDialog=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[CustomMessages]
english.AssocXr=Associate .xr files and .xrproj projects with xr-code-studio
spanish.AssocXr=Asociar archivos .xr y proyectos .xrproj con xr-code-studio
english.AddPath=Add xr and xrcs to current user PATH (no administrator rights required)
spanish.AddPath=Agregar xr y xrcs al PATH del usuario actual (sin permisos de administrador)
english.MissingR=R was not detected on this machine. You can use static mode immediately or install R for Windows from https://cran.r-project.org/bin/windows/base/
spanish.MissingR=No se detectó R instalado en este equipo. Puedes usar el modo estático de inmediato o instalar R para Windows desde https://cran.r-project.org/bin/windows/base/
english.ProjectFileDesc=xr-code-studio Project
spanish.ProjectFileDesc=Proyecto xr-code-studio
english.ScriptFileDesc=Extended R Script (.xr)
spanish.ScriptFileDesc=Script Extended R (.xr)

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "addpath"; Description: "{cm:AddPath}"; Flags: checkedonce
Name: "assocxr"; Description: "{cm:AssocXr}"; Flags: checkedonce

[Files]
Source: "..\..\dist\win-stage\bin\xrcs.exe"; DestDir: "{app}\bin"; Flags: ignoreversion
Source: "..\..\dist\win-stage\bin\xr.exe"; DestDir: "{app}\bin"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\NOTICE.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\bin\{#MyAppExeName}"; Parameters: "desktop"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\bin\{#MyAppExeName}"; Parameters: "desktop"; Tasks: desktopicon

[Registry]
; Per-user file associations under HKCU (zero admin rights)
Root: HKCU; Subkey: "Software\Classes\.xrproj"; ValueType: string; ValueName: ""; ValueData: "XrCodeStudio.Project"; Flags: uninsdeletevalue; Tasks: assocxr
Root: HKCU; Subkey: "Software\Classes\.xr"; ValueType: string; ValueName: ""; ValueData: "XrCodeStudio.Script"; Flags: uninsdeletevalue; Tasks: assocxr
Root: HKCU; Subkey: "Software\Classes\XrCodeStudio.Project"; ValueType: string; ValueName: ""; ValueData: "{cm:ProjectFileDesc}"; Flags: uninsdeletekey; Tasks: assocxr
Root: HKCU; Subkey: "Software\Classes\XrCodeStudio.Project\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\bin\xrcs.exe"" desktop --project ""%1"""; Tasks: assocxr
Root: HKCU; Subkey: "Software\Classes\XrCodeStudio.Script"; ValueType: string; ValueName: ""; ValueData: "{cm:ScriptFileDesc}"; Flags: uninsdeletekey; Tasks: assocxr
Root: HKCU; Subkey: "Software\Classes\XrCodeStudio.Script\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\bin\xrcs.exe"" desktop --project ""%1"""; Tasks: assocxr
; Per-user PATH update
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}\bin"; Check: NeedsAddPath(ExpandConstant('{app}\bin')); Tasks: addpath

[Run]
Filename: "{app}\bin\{#MyAppExeName}"; Parameters: "desktop"; Description: "{cm:LaunchProgram,{#MyAppName}}"; Flags: nowait postinstall skipifsilent

[Code]
function NeedsAddPath(Param: string): boolean;
var
  OrigPath: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OrigPath) then
  begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + UpperCase(Param) + ';', ';' + UpperCase(OrigPath) + ';') = 0;
end;

function HasCRANR(): boolean;
var
  Dummy: string;
begin
  Result := RegQueryStringValue(HKEY_LOCAL_MACHINE, 'Software\R-core\R', 'InstallPath', Dummy)
    or RegQueryStringValue(HKEY_CURRENT_USER, 'Software\R-core\R', 'InstallPath', Dummy)
    or DirExists(ExpandConstant('{pf}\R'))
    or DirExists(ExpandConstant('{localappdata}\Programs\R'));
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and (not HasCRANR()) and (not WizardSilent()) then
  begin
    MsgBox(CustomMessage('MissingR'), mbInformation, MB_OK);
  end;
end;

procedure RemoveDirFromUserPath(const DirToRemove: string);
var
  OrigPath, NewPath, Entry: string;
  P: Integer;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OrigPath) then
    exit;
  NewPath := '';
  while OrigPath <> '' do
  begin
    P := Pos(';', OrigPath);
    if P > 0 then
    begin
      Entry := Copy(OrigPath, 1, P - 1);
      OrigPath := Copy(OrigPath, P + 1, Length(OrigPath) - P);
    end
    else
    begin
      Entry := OrigPath;
      OrigPath := '';
    end;
    if (Entry <> '') and (CompareText(Entry, DirToRemove) <> 0) then
    begin
      if NewPath <> '' then
        NewPath := NewPath + ';';
      NewPath := NewPath + Entry;
    end;
  end;
  RegWriteExpandStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', NewPath);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    RemoveDirFromUserPath(ExpandConstant('{app}\bin'));
  end;
end;
