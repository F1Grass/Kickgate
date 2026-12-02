; Windows installer for Kickgate (built by .github/workflows/release.yml).
; Installs for the current user only (no admin rights needed) into
; %LOCALAPPDATA%\Programs\Kickgate, with a Start menu shortcut and an uninstaller.
; Settings and logins live in %APPDATA%\app.kickgate.desktop and are kept on uninstall.

Unicode true
!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!define APP "Kickgate"
!define EXE "kickgate.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Kickgate"

Name "${APP}"
OutFile "..\target\release\Kickgate_${VERSION}_x64-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
InstallDirRegKey HKCU "Software\${APP}" "InstallDir"
RequestExecutionLevel user
Icon "..\crates\kickgate-app\assets\icon.ico"
UninstallIcon "..\crates\kickgate-app\assets\icon.ico"
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!define MUI_ICON "..\crates\kickgate-app\assets\icon.ico"
!define MUI_UNICON "..\crates\kickgate-app\assets\icon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Kickgate"
  ; close a running Kickgate so its file can be replaced
  nsExec::Exec 'taskkill /IM ${EXE} /F'
  SetOutPath "$INSTDIR"
  File "..\target\release\${EXE}"
  File "..\crates\kickgate-app\assets\icon.ico"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortCut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}" "" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "Software\${APP}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "Kickgate"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /IM ${EXE} /F'
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}.lnk"
  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "Software\${APP}"
SectionEnd
