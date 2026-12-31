; WiScripts Native Windows 11 Pure Mica — NSIS Migration & OTA Installer
; Designed to seamlessly upgrade existing Tauri v1.8.2 installations in-place:
; - Same InstallDir: $LOCALAPPDATA\WiScripts
; - Same executable name: wiscripts_windows.exe (preserves pinned taskbar & Start Menu shortcuts)
; - Same Uninstall registry key: HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\WiScripts
; - Preserves user data folders: logs, ScriptsLibCache, TempScripts
; - Supports Tauri updater & native updater flags: /S (silent), /P (passive), /R (relaunch), /UPDATE

Unicode True

!ifndef VERSION
  !define VERSION "2.0.0"
!endif
!ifndef EXE_SOURCE
  !define EXE_SOURCE "..\target\release\wiscripts-native.exe"
!endif
!ifndef ICON_SOURCE
  !define ICON_SOURCE "..\..\src-tauri\icons\icon.ico"
!endif
!ifndef OUTFILE
  !define OUTFILE "..\target\release\WiScripts_${VERSION}_x64-setup.exe"
!endif

!define PRODUCT_NAME "WiScripts"
!define PRODUCT_PUBLISHER "wiscripts"
!define PRODUCT_EXE "wiscripts_windows.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\WiScripts"

Name "${PRODUCT_NAME} ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\${PRODUCT_NAME}"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!define MUI_ICON "${ICON_SOURCE}"
!define MUI_UNICON "${ICON_SOURCE}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${PRODUCT_EXE}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "Russian"
!insertmacro MUI_LANGUAGE "English"

Var IsPassive
Var ShouldRelaunch

Function .onInit
  StrCpy $IsPassive "0"
  StrCpy $ShouldRelaunch "0"

  ${GetParameters} $R0
  ${GetOptions} $R0 "/P" $R1
  ${IfNot} ${Errors}
    StrCpy $IsPassive "1"
    SetSilent silent
  ${EndIf}
  ${GetOptions} $R0 "/UPDATE" $R1
  ${IfNot} ${Errors}
    StrCpy $IsPassive "1"
    SetSilent silent
  ${EndIf}
  ${GetOptions} $R0 "/R" $R1
  ${IfNot} ${Errors}
    StrCpy $ShouldRelaunch "1"
  ${EndIf}
FunctionEnd

Section "WiScripts" SecMain
  SectionIn RO

  ; Gracefully close any running instance (both old Tauri and new native binary name)
  nsExec::ExecToStack 'taskkill /F /IM ${PRODUCT_EXE}'
  Pop $0
  Pop $1
  nsExec::ExecToStack 'taskkill /F /IM wiscripts-native.exe'
  Pop $0
  Pop $1
  Sleep 600

  SetOutPath "$INSTDIR"

  ; Install native Pure Mica binary under the exact legacy name so all shortcuts keep working
  File "/oname=${PRODUCT_EXE}" "${EXE_SOURCE}"

  ; Write uninstaller
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ; Update Start Menu shortcut
  CreateShortCut "$SMPROGRAMS\${PRODUCT_NAME}.lnk" "$INSTDIR\${PRODUCT_EXE}" "" "$INSTDIR\${PRODUCT_EXE}" 0

  ; Update Desktop shortcut if one already exists or interactive install
  ${If} ${FileExists} "$DESKTOP\${PRODUCT_NAME}.lnk"
    CreateShortCut "$DESKTOP\${PRODUCT_NAME}.lnk" "$INSTDIR\${PRODUCT_EXE}" "" "$INSTDIR\${PRODUCT_EXE}" 0
  ${ElseIf} $IsPassive == "0"
    CreateShortCut "$DESKTOP\${PRODUCT_NAME}.lnk" "$INSTDIR\${PRODUCT_EXE}" "" "$INSTDIR\${PRODUCT_EXE}" 0
  ${EndIf}

  ; Update Windows Apps & Features Uninstall entry (exact match with Tauri v1.8.2)
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${PRODUCT_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "${PRODUCT_PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" '"$INSTDIR\${PRODUCT_EXE}"'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" "$0"

  ; Relaunch updated app automatically when triggered by OTA updater (/R)
  ${If} $ShouldRelaunch == "1"
    Exec '"$INSTDIR\${PRODUCT_EXE}"'
  ${EndIf}
SectionEnd

Section "Uninstall"
  nsExec::ExecToStack 'taskkill /F /IM ${PRODUCT_EXE}'
  Pop $0
  Pop $1
  Sleep 300

  Delete "$INSTDIR\${PRODUCT_EXE}"
  Delete "$INSTDIR\uninstall.exe"
  Delete "$SMPROGRAMS\${PRODUCT_NAME}.lnk"
  Delete "$DESKTOP\${PRODUCT_NAME}.lnk"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"

  ; Only remove install directory if empty (preserves logs / caches if present)
  RMDir "$INSTDIR"
SectionEnd
