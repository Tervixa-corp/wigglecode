; Tervixa Wiggle - self-contained native Windows installer.
;
; Bundles the native Rust + WebView2 desktop application (Tervixa Wiggle.exe)
; together with the isolated bundled AI engine, built-in MCP bridge, bundled skills,
; and license metadata.
; Installs per-user under %LOCALAPPDATA%\Programs so no administrator rights
; are required and the install never touches a machine-wide location.

Unicode true
SetCompressor /SOLID lzma
SetCompressorDictSize 64

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "TextFunc.nsh"

!define APP_NAME        "wigglecode"
!ifndef APP_VERSION
  !define APP_VERSION   "1.3.0"
!endif
!define APP_PUBLISHER   "Tervixa Corporation"
!define APP_EXE         "Wiggle.exe"
!define UNINST_KEY      "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wiggle"
!define UNINST_DATA     "Software\Tervixa\Wiggle"

Name "${APP_NAME}"
OutFile "..\releases\Wiggle-${APP_VERSION}-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\Wiggle"
InstallDirRegKey HKCU "${UNINST_DATA}" "InstallDir"
RequestExecutionLevel user
BrandingText "${APP_NAME} - developed by ${APP_PUBLISHER}"

VIProductVersion "${APP_VERSION}.0"
VIAddVersionKey "ProductName"     "${APP_NAME}"
VIAddVersionKey "CompanyName"     "${APP_PUBLISHER}"
VIAddVersionKey "FileDescription" "${APP_NAME} installer"
VIAddVersionKey "FileVersion"     "${APP_VERSION}"
VIAddVersionKey "ProductVersion"  "${APP_VERSION}"
VIAddVersionKey "LegalCopyright"  "MIT License. Developed by Tervixa Corporation."

!define MUI_ICON   "stage\icon.ico"
!define MUI_UNICON "stage\icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Start ${APP_NAME}"
!define MUI_FINISHPAGE_LINK "Developed by Tervixa Corporation"
!define MUI_FINISHPAGE_LINK_LOCATION "https://tervixa.in"
!define MUI_WELCOMEPAGE_TITLE "${APP_NAME}"
!define MUI_WELCOMEPAGE_TEXT "This installs ${APP_NAME} ${APP_VERSION}, a native local-first AI software engineering desktop app by ${APP_PUBLISHER}.$\r$\n$\r$\nIt includes the native Windows desktop interface powered by the bundled AI engine (there is nothing to install separately). Nothing is installed machine-wide and no administrator rights are needed.$\r$\n$\r$\nYour API keys, sessions, plugins and memory stay on this machine."

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "stage\LICENSE"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

; Stop any running native or legacy instances so files can be replaced.
!macro KILL_RUNNING
  nsExec::Exec '"$SYSDIR\taskkill.exe" /IM "${APP_EXE}" /T /F'
  Pop $0
  nsExec::Exec '"$SYSDIR\taskkill.exe" /IM "wiggle-ui.exe" /T /F'
  Pop $0
  ClearErrors
!macroend

Function .onInit
  !insertmacro KILL_RUNNING
FunctionEnd

Section "Tervixa Wiggle" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"

  ; Remove legacy WebView/Node/debug files if upgrading over an older folder.
  RMDir /r "$INSTDIR\app"
  RMDir /r "$INSTDIR\node"
  Delete "$INSTDIR\Microsoft.Web.WebView2*.dll"
  Delete "$INSTDIR\wiggle-ui.exe"
  Delete "$INSTDIR\Tervixa Wiggle.exe.old-launcher"
  ClearErrors

  File /r "stage\*.*"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateDirectory "$SMPROGRAMS\Wiggle"
  ; Set shortcut "Start in" working directory to user profile (never System32/install dir)
  SetOutPath "$PROFILE"
  CreateShortcut "$SMPROGRAMS\Wiggle\Wiggle.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\icon.ico" 0
  CreateShortcut "$SMPROGRAMS\Wiggle\Uninstall Wiggle.lnk" "$INSTDIR\Uninstall.exe"
  CreateShortcut "$DESKTOP\Wiggle.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\icon.ico" 0
  SetOutPath "$INSTDIR"

  WriteRegStr HKCU "${UNINST_DATA}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegStr HKCU "${UNINST_KEY}" "URLInfoAbout" "https://tervixa.in"
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" 262000
SectionEnd

Section "Uninstall"
  !insertmacro KILL_RUNNING
  nsExec::Exec '"$SYSDIR\taskkill.exe" /IM "opencode.exe" /T /F'
  Pop $0
  ClearErrors

  Delete "$DESKTOP\Wiggle.lnk"
  Delete "$DESKTOP\wigglecode.lnk"
  Delete "$DESKTOP\Tervixa Wiggle.lnk"
  RMDir /r "$SMPROGRAMS\Wiggle"
  RMDir /r "$SMPROGRAMS\wigglecode"
  RMDir /r "$SMPROGRAMS\Tervixa Wiggle"

  RMDir /r "$INSTDIR"
  Delete "$INSTDIR\Uninstall.exe"

  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "${UNINST_DATA}"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\wigglecode"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tervixa Wiggle"
  DeleteRegKey HKCU "Software\Tervixa\Wiggle"

  ; Delete all user app data (settings, chat history, sessions, memory, engine data, caches)
  RMDir /r "$PROFILE\.wiggle"
  RMDir /r "$LOCALAPPDATA\Wiggle"
  RMDir /r "$LOCALAPPDATA\wigglecode"
  RMDir /r "$LOCALAPPDATA\Tervixa Wiggle"
  RMDir /r "$APPDATA\Wiggle"
  RMDir /r "$APPDATA\wigglecode"
  RMDir /r "$APPDATA\Tervixa Wiggle"
SectionEnd
