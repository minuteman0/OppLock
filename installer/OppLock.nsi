; OppLock Standalone Windows x64 Setup Script (NSIS 3 + MUI2)
; Elevates ONCE during installation to install OppLock into %ProgramFiles%\OppLock
; and (when built with /DWITH_DRIVERS) silently installs unmodified EV-signed
; Nefarius ViGEmBus and HidHide kernel drivers.
;
; Everyday launches of opplock.exe run asInvoker with zero UAC prompts.
; Uninstall strictly preserves user settings & drift odometer in %APPDATA%\OppLock\.

Unicode True
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"

!ifndef APP_VERSION
  !define APP_VERSION "0.1.0"
!endif
!ifndef BIN_DIR
  !define BIN_DIR "..\target\release"
!endif
!ifndef REPO_ROOT
  !define REPO_ROOT ".."
!endif
!ifndef DRIVER_CACHE_DIR
  !define DRIVER_CACHE_DIR "cache"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\OppLock-${APP_VERSION}-Setup-x64.exe"
!endif

!define APP_NAME "OppLock"
!define APP_PUBLISHER "OppLock Contributors"
!define APP_EXE "opplock.exe"
!define APP_CLI_EXE "opplock-cli.exe"
!define UNINSTALL_REG_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\OppLock"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$PROGRAMFILES64\${APP_NAME}"
InstallDirRegKey HKLM "${UNINSTALL_REG_KEY}" "InstallLocation"
RequestExecutionLevel admin
BrandingText "${APP_NAME} ${APP_VERSION} (MIT License)"

; ── Modern UI Pages ──────────────────────────────────────────────────────────
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${APP_NAME} now"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${REPO_ROOT}\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "PortugueseBR"

; ── Pre-Install Checks ───────────────────────────────────────────────────────
Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP|MB_OK "${APP_NAME} requires 64-bit Windows 10 or Windows 11."
    Abort
  ${EndIf}
  SetRegView 64
FunctionEnd

Function un.onInit
  SetRegView 64
FunctionEnd

; ── Sections ─────────────────────────────────────────────────────────────────
Section "${APP_NAME} Core Application (Required)" SecCore
  SectionIn RO

  SetOutPath "$INSTDIR"
  File "${BIN_DIR}\${APP_EXE}"
  File "${BIN_DIR}\${APP_CLI_EXE}"
  File "${REPO_ROOT}\LICENSE"
  File "${REPO_ROOT}\THIRD_PARTY_NOTICES.md"

  ; Start Menu shortcut
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk" "$INSTDIR\Uninstall.exe"

  ; Write uninstaller and Add/Remove Programs metadata
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKLM "${UNINSTALL_REG_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKLM "${UNINSTALL_REG_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTALL_REG_KEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKLM "${UNINSTALL_REG_KEY}" "EstimatedSize" "$0"
SectionEnd

Section "Desktop Shortcut" SecDesktop
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
SectionEnd

!ifdef WITH_DRIVERS
Section "ViGEmBus 1.22.0 Virtual Gamepad Driver (Recommended)" SecViGEm
  ; Check if ViGEmBus kernel service already exists before running installer
  ReadRegStr $0 HKLM "SYSTEM\CurrentControlSet\Services\ViGEmBus" "ImagePath"
  ${If} $0 != ""
    DetailPrint "ViGEmBus driver already installed — skipping."
  ${Else}
    DetailPrint "Installing Nefarius ViGEmBus 1.22.0 silently..."
    InitPluginsDir
    File "/oname=$PLUGINSDIR\ViGEmBus_1.22.0_x64_x86_arm64.exe" "${DRIVER_CACHE_DIR}\ViGEmBus_1.22.0_x64_x86_arm64.exe"
    ExecWait '"$PLUGINSDIR\ViGEmBus_1.22.0_x64_x86_arm64.exe" /qn /norestart' $1
    ${If} $1 == 0
      DetailPrint "ViGEmBus installed successfully."
    ${ElseIf} $1 == 3010
      DetailPrint "ViGEmBus installed (reboot recommended)."
      SetRebootFlag true
    ${Else}
      DetailPrint "ViGEmBus installer exited with code $1."
    ${EndIf}
  ${EndIf}
SectionEnd

Section "HidHide 1.5.230 Controller Cloaking Driver (Recommended)" SecHidHide
  ; Check if HidHide kernel service already exists before running installer
  ReadRegStr $0 HKLM "SYSTEM\CurrentControlSet\Services\HidHide" "ImagePath"
  ${If} $0 != ""
    DetailPrint "HidHide driver already installed — skipping."
  ${Else}
    DetailPrint "Installing Nefarius HidHide 1.5.230 silently..."
    InitPluginsDir
    File "/oname=$PLUGINSDIR\HidHide_1.5.230_x64.exe" "${DRIVER_CACHE_DIR}\HidHide_1.5.230_x64.exe"
    ExecWait '"$PLUGINSDIR\HidHide_1.5.230_x64.exe" /quiet /norestart' $1
    ${If} $1 == 0
      DetailPrint "HidHide installed successfully."
    ${ElseIf} $1 == 3010
      DetailPrint "HidHide installed (reboot recommended to activate filter driver)."
      SetRebootFlag true
    ${Else}
      DetailPrint "HidHide installer exited with code $1."
    ${EndIf}
  ${EndIf}
SectionEnd
!endif

; ── Component Descriptions ───────────────────────────────────────────────────
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "Installs OppLock GUI, opplock-cli profiler, and MIT license files to Program Files."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Creates a Desktop shortcut for OppLock."
  !ifdef WITH_DRIVERS
    !insertmacro MUI_DESCRIPTION_TEXT ${SecViGEm} "Installs Nefarius ViGEmBus (BSD-3) silently for Xbox 360 virtual controller emulation."
    !insertmacro MUI_DESCRIPTION_TEXT ${SecHidHide} "Installs Nefarius HidHide (BSD-3) silently to prevent duplicate controller input in Forza."
  !endif
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; ── Uninstaller (Strictly Preserves %APPDATA%\OppLock\settings.json) ─────────
Section "Uninstall"
  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\${APP_CLI_EXE}"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD_PARTY_NOTICES.md"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"
  Delete "$DESKTOP\${APP_NAME}.lnk"

  DeleteRegKey HKLM "${UNINSTALL_REG_KEY}"

  ; User preferences, custom presets, and drift odometer in %APPDATA%\OppLock\
  ; are intentionally preserved across uninstalls and upgrades.
  DetailPrint "User settings in %APPDATA%\OppLock\ were preserved."
SectionEnd
