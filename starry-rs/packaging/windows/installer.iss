; Inno Setup 6 script for Starry Night (per-user, zero-UAC).
; Compile via starry-rs/packaging/build-windows.ps1 or:
;   ISCC.exe /DAppVersion=0.2.2 /DPayloadDir=... /DOutputDir=... installer.iss

#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif
#ifndef PayloadDir
  #define PayloadDir "..\..\target\release\_stage-windows-x64"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\target\release\dist-windows"
#endif
#ifndef OutputBaseFilename
  #define OutputBaseFilename "starry-night-" + AppVersion + "-windows-x64-install"
#endif

[Setup]
AppId={{7B2E4C91-8A4D-4F6E-9B12-5C8D3E1F4A90}
AppName=Starry Night
AppVersion={#AppVersion}
AppVerName=Starry Night {#AppVersion}
VersionInfoVersion={#AppVersion}.0
AppPublisher=2bitoperations
AppPublisherURL=https://github.com/2bitoperations/StarryExcusesForAMacScreensaver
AppSupportURL=https://github.com/2bitoperations/StarryExcusesForAMacScreensaver/issues
DefaultDirName={localappdata}\Programs\StarryNight
DisableDirPage=auto
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\branding\starry.ico
UninstallDisplayIcon={app}\StarryNight.scr
UninstallDisplayName=Starry Night
CloseApplications=yes
CloseApplicationsFilter=*.exe,*.scr
RestartApplications=no
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "setscreensaver"; Description: "Set Starry Night as your active Windows screensaver"; Flags: checkedonce

[Files]
Source: "{#PayloadDir}\StarryNight.scr"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PayloadDir}\starry-app.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#PayloadDir}\README.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Starry Night"; Filename: "{app}\starry-app.exe"; IconFilename: "{app}\StarryNight.scr"
Name: "{autoprograms}\Starry Night Settings"; Filename: "{app}\StarryNight.scr"; Parameters: "/c"; IconFilename: "{app}\StarryNight.scr"

[Run]
Filename: "control.exe"; Parameters: "desk.cpl,,@screensaver"; Description: "Open Screen Saver Settings (preview and wait time)"; Flags: nowait postinstall skipifsilent

[Code]
function SystemParametersInfoW(uiAction, uiParam: Cardinal; pvParam: LongWord; fWinIni: Cardinal): Boolean;
  external 'SystemParametersInfoW@user32.dll stdcall';

function GetShortPathNameW(lpszLongPath: string; lpszShortPath: string; cchBuffer: Cardinal): Cardinal;
  external 'GetShortPathNameW@kernel32.dll stdcall';

const
  SPI_SETSCREENSAVEACTIVE = $0011;
  SPIF_UPDATEINIFILE = $0001;
  SPIF_SENDCHANGE = $0002;
  PS_UNINSTALL_KEY = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\StarryNight';
  DESKTOP_KEY = 'Control Panel\Desktop';
  MARKER_KEY = 'Software\StarryNight';

function TryShortPath(const FullPath: string): string;
var
  Buf: string;
  Len: Cardinal;
  Candidate: string;
begin
  Result := FullPath;
  if Pos(' ', FullPath) = 0 then
    Exit;
  SetLength(Buf, 1024);
  Len := GetShortPathNameW(FullPath, Buf, 1024);
  if (Len > 0) and (Len < 1024) then
  begin
    Candidate := Copy(Buf, 1, Len);
    if Pos(' ', Candidate) = 0 then
      Result := Candidate;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  ScrPath: string;
  TimeoutVal: string;
begin
  if CurStep = ssInstall then
  begin
    { Clean up any prior PowerShell-based ARP registration or helper files so Installed Apps stays deduped. }
    RegDeleteKeyIncludingSubkeys(HKCU, PS_UNINSTALL_KEY);
    DeleteFile(ExpandConstant('{app}\uninstall.cmd'));
    DeleteFile(ExpandConstant('{app}\uninstall.ps1'));
  end
  else if CurStep = ssPostInstall then
  begin
    if WizardIsTaskSelected('setscreensaver') then
    begin
      ScrPath := TryShortPath(ExpandConstant('{app}\StarryNight.scr'));
      RegWriteStringValue(HKCU, DESKTOP_KEY, 'SCRNSAVE.EXE', ScrPath);
      RegWriteStringValue(HKCU, DESKTOP_KEY, 'ScreenSaveActive', '1');
      if (not RegQueryStringValue(HKCU, DESKTOP_KEY, 'ScreenSaveTimeOut', TimeoutVal)) or
         (TimeoutVal = '') or (TimeoutVal = '0') then
        RegWriteStringValue(HKCU, DESKTOP_KEY, 'ScreenSaveTimeOut', '600');
      RegWriteStringValue(HKCU, MARKER_KEY, 'ScrnsaveValue', ScrPath);
      SystemParametersInfoW(SPI_SETSCREENSAVEACTIVE, 1, 0, SPIF_UPDATEINIFILE or SPIF_SENDCHANGE);
    end;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  OurScr: string;
  CurrentScr: string;
begin
  if CurUninstallStep = usUninstall then
  begin
    if RegQueryStringValue(HKCU, MARKER_KEY, 'ScrnsaveValue', OurScr) and
       RegQueryStringValue(HKCU, DESKTOP_KEY, 'SCRNSAVE.EXE', CurrentScr) then
    begin
      if CompareText(CurrentScr, OurScr) = 0 then
      begin
        RegDeleteValue(HKCU, DESKTOP_KEY, 'SCRNSAVE.EXE');
        RegWriteStringValue(HKCU, DESKTOP_KEY, 'ScreenSaveActive', '0');
        SystemParametersInfoW(SPI_SETSCREENSAVEACTIVE, 0, 0, SPIF_UPDATEINIFILE or SPIF_SENDCHANGE);
      end;
    end;
    RegDeleteKeyIncludingSubkeys(HKCU, MARKER_KEY);
  end;
end;
