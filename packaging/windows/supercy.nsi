; Supercy for Windows: the installer of the release, built by scripts/release/build-windows.ps1:
;
;   makensis /DVERSION=0.1.0 /DEXE=target\release\supercy.exe /DOUTFILE=dist\supercy_0.1.0_windows_amd64-setup.exe packaging\windows\supercy.nsi
;
; Installs for the current user only (no administrator prompt) into %LOCALAPPDATA%\Programs\Supercy,
; with a Start menu shortcut and an entry in Settings > Apps. The uninstaller removes the program,
; the shortcut, that entry and the "Start with Windows" value; the clipboard history, its key and
; the settings are never removed. /S installs or uninstalls silently.

Unicode true
!include "LogicLib.nsh"

!ifndef VERSION
  !error "pass /DVERSION=X.Y.Z"
!endif
!ifndef EXE
  !error "pass /DEXE=<path to supercy.exe>"
!endif
!ifndef OUTFILE
  !error "pass /DOUTFILE=<path of the installer>"
!endif

!define APP "Supercy"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP}"
; Written by the app when "Start with Windows" is on (apps/windows/src/startup.rs).
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${APP}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails nevershow
ShowUninstDetails nevershow

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${APP} installer"
VIAddVersionKey "LegalCopyright" "weikxs"

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

; Replacing supercy.exe fails while it runs: ask to quit it (silent installs give up).
!macro RemoveExe un
  Function ${un}RemoveExe
    retry:
      ClearErrors
      Delete "$INSTDIR\supercy.exe"
      ${If} ${Errors}
        MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION \
          "${APP} is running. Quit it (tray icon > Quit), then choose Retry." /SD IDCANCEL IDRETRY retry
        Abort "${APP} is running; nothing was changed."
      ${EndIf}
  FunctionEnd
!macroend
!insertmacro RemoveExe ""
!insertmacro RemoveExe "un."

Section "Install"
  SetOutPath "$INSTDIR"
  ${If} ${FileExists} "$INSTDIR\supercy.exe"
    Call RemoveExe
  ${EndIf}
  File "/oname=supercy.exe" "${EXE}"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\supercy.exe"

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "weikxs"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\supercy.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Call un.RemoveExe
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}.lnk"
  DeleteRegValue HKCU "${RUN_KEY}" "${APP}"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
