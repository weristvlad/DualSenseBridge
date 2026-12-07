; DualSense Bridge - All-in-One Windows x64 Setup Wizard (NSIS Modern UI 2)
; Bundles DualSenseBridge.exe, opus.dll (BT Speaker/3.5mm/Mic), official signed usbip-win2, and Nefarius HidHide.

Unicode true
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"

!define APP_NAME "DualSense Bridge"
!define APP_EXE "DualSenseBridge.exe"
!define APP_VERSION "0.1.0"
!define APP_PUBLISHER "DualSense Bridge"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\DualSenseBridge"

; Paths passed via -D flags from build script (with sensible defaults)
!ifndef STAGE_DIR
  !define STAGE_DIR "..\..\dist\installer-stage"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\..\dist\DualSenseBridge-Setup-x64.exe"
!endif
!ifndef ICON_FILE
  !define ICON_FILE "..\..\crates\dualsense-win\assets\app.ico"
!endif

Name "${APP_NAME} ${APP_VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$PROGRAMFILES64\DualSenseBridge"
InstallDirRegKey HKLM "${UNINST_KEY}" "InstallLocation"
RequestExecutionLevel admin
ShowInstDetails show
ShowUninstDetails show

VIProductVersion "0.1.0.0"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "CompanyName" "${APP_PUBLISHER}"
VIAddVersionKey "FileDescription" "${APP_NAME} Windows x64 All-in-One Setup"
VIAddVersionKey "FileVersion" "${APP_VERSION}"
VIAddVersionKey "ProductVersion" "${APP_VERSION}"

; Modern UI configuration
!define MUI_ICON "${ICON_FILE}"
!define MUI_UNICON "${ICON_FILE}"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_SMALLDESC

!define MUI_WELCOMEPAGE_TITLE "Welcome to ${APP_NAME} Setup"
!define MUI_WELCOMEPAGE_TEXT "This wizard installs ${APP_NAME} along with everything needed to use a Bluetooth DualSense / DualSense Edge in Death Stranding 2 and Sony libScePad PC games:$\r$\n$\r$\n  - Native Windows Driver Settings & 2D Hardware Test App$\r$\n  - 64-bit Opus Runtime (Controller Speaker, 3.5mm Audio & Mic)$\r$\n  - usbip-win2 Virtual Composite USB Driver (Microsoft-signed)$\r$\n  - Nefarius HidHide (prevents double-controller conflicts)$\r$\n$\r$\nClick Next to continue."

!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${APP_NAME}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "${APP_NAME} requires 64-bit Windows 10 or Windows 11."
    Abort
  ${EndIf}
  SetRegView 64
  SetShellVarContext all
  InitPluginsDir
FunctionEnd

Section "!DualSense Bridge + Opus Audio (Required)" SecCore
  SectionIn RO

  DetailPrint "Stopping any running instance of ${APP_NAME}..."
  nsExec::ExecToLog 'taskkill /F /IM "${APP_EXE}"'

  SetOutPath "$INSTDIR"
  File "${STAGE_DIR}\${APP_EXE}"
  File "${STAGE_DIR}\opus.dll"
  File "${STAGE_DIR}\setup-windows-deps.ps1"

  ; Start Menu shortcuts
  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk" "$INSTDIR\Uninstall.exe"

  ; Uninstaller & Add/Remove Programs registration
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKLM "${UNINST_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKLM "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKLM "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoRepair" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "EstimatedSize" 8192
SectionEnd

Section "usbip-win2 Virtual USB Driver (Required for HD Haptics & Triggers)" SecUsbip
  ${If} ${FileExists} "$PROGRAMFILES64\USBip\usbip.exe"
    DetailPrint "usbip-win2 is already installed - skipping."
  ${Else}
    DetailPrint "Extracting official signed usbip-win2 installer..."
    SetOutPath "$PLUGINSDIR"
    File "${STAGE_DIR}\USBip-x64.exe"
    DetailPrint "Installing usbip-win2 Virtual USB Driver (please wait)..."
    ExecWait '"$PLUGINSDIR\USBip-x64.exe" /SP- /VERYSILENT /SUPPRESSMSGBOXES /NORESTART' $0
    ${If} $0 == 0
    ${OrIf} $0 == 3010
      DetailPrint "usbip-win2 installed successfully (exit $0)."
      SetRebootFlag true
    ${Else}
      DetailPrint "usbip-win2 installer returned code $0 - you can also install it via the app."
    ${EndIf}
  ${EndIf}
SectionEnd

Section "Nefarius HidHide (Recommended - prevents double controller)" SecHidHide
  ${If} ${FileExists} "$PROGRAMFILES64\Nefarius Software Solutions\HidHide\x64\HidHideCLI.exe"
    DetailPrint "Nefarius HidHide is already installed - skipping."
  ${Else}
    DetailPrint "Extracting official signed Nefarius HidHide installer..."
    SetOutPath "$PLUGINSDIR"
    File "${STAGE_DIR}\HidHide-x64.exe"
    DetailPrint "Installing Nefarius HidHide Driver (please wait)..."
    ExecWait '"$PLUGINSDIR\HidHide-x64.exe" /exenoui /qn /norestart' $0
    ${If} $0 == 0
    ${OrIf} $0 == 3010
      DetailPrint "HidHide installed successfully (exit $0)."
      SetRebootFlag true
    ${Else}
      DetailPrint "HidHide installer returned code $0 - you can also install it via the app."
    ${EndIf}
  ${EndIf}
SectionEnd

Section "Desktop Shortcut" SecDesktop
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0
SectionEnd

Section /o "Start DualSense Bridge with Windows (Minimized to Tray)" SecStartup
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "DualSenseBridge" '"$INSTDIR\${APP_EXE}" --minimized'
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "Installs DualSenseBridge.exe (Settings + 2D Hardware Test + System Tray) and 64-bit opus.dll for Bluetooth controller speaker and 3.5mm audio."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecUsbip} "Installs Microsoft-signed usbip-win2 virtual USB host controller driver so Death Stranding 2 sees a native wired Composite USB DualSense."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecHidHide} "Installs Nefarius HidHide driver so DualSenseBridge can automatically cloak the raw Bluetooth pad from Steam and games."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Places a shortcut on the Desktop."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStartup} "Automatically launches DualSense Bridge minimized in the System Tray when Windows starts."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function un.onInit
  SetRegView 64
  SetShellVarContext all
FunctionEnd

Section "Uninstall"
  nsExec::ExecToLog 'taskkill /F /IM "${APP_EXE}"'
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "DualSenseBridge"

  Delete "$DESKTOP\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"

  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\opus.dll"
  Delete "$INSTDIR\setup-windows-deps.ps1"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  DeleteRegKey HKLM "${UNINST_KEY}"
SectionEnd
