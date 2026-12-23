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
  !define APP_VERSION   "1.5.0"
!endif
!ifndef APP_FILE_VERSION
  !define APP_FILE_VERSION "${APP_VERSION}"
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

VIProductVersion "${APP_FILE_VERSION}.0"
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

; Stop any running instances launched from $INSTDIR so files can be replaced
; without killing unrelated system-wide processes (e.g. another opencode.exe).
!macro KILL_RUNNING
  ${If} "$INSTDIR" != ""
    System::Call 'kernel32::SetEnvironmentVariable(t "WIGGLE_INSTDIR", t "$INSTDIR")'
    nsExec::Exec `"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "try { if ($$env:WIGGLE_INSTDIR) { $$d = [System.IO.Path]::GetFullPath($$env:WIGGLE_INSTDIR).TrimEnd([char]92) + [char]92; Get-Process -Name 'Wiggle','wiggle-ui','opencode' -ErrorAction SilentlyContinue | Where-Object { $$_.Path -and $$_.Path.StartsWith($$d, [StringComparison]::OrdinalIgnoreCase) } | Stop-Process -Force -ErrorAction SilentlyContinue } } catch {}"`
    Pop $0
    ClearErrors
  ${EndIf}
!macroend

Function .onVerifyInstDir
  Push $0
  Push $1
  Push $2

  StrCpy $0 "$INSTDIR"
  ${Do}
    StrCpy $1 $0 1 -1
    ${If} $1 != "\"
      ${ExitDo}
    ${EndIf}
    StrCpy $0 $0 -1
  ${Loop}

  StrLen $2 $0
  ${If} $2 <= 3
  ${OrIf} $0 == "$WINDIR"
  ${OrIf} $0 == "$SYSDIR"
  ${OrIf} $0 == "$PROGRAMFILES"
  ${OrIf} $0 == "$PROGRAMFILES64"
  ${OrIf} $0 == "$PROFILE"
  ${OrIf} $0 == "$LOCALAPPDATA"
  ${OrIf} $0 == "$APPDATA"
    Pop $2
    Pop $1
    Pop $0
    Abort
  ${EndIf}

  StrCpy $1 $0 "" -7
  ${If} $1 == "\Wiggle"
    Goto InstDirOk
  ${EndIf}
  StrCpy $1 $0 "" -11
  ${If} $1 == "\wigglecode"
    Goto InstDirOk
  ${EndIf}
  StrCpy $1 $0 "" -15
  ${If} $1 == "\Tervixa Wiggle"
    Goto InstDirOk
  ${EndIf}

  Pop $2
  Pop $1
  Pop $0
  Abort

InstDirOk:
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

Section "Tervixa Wiggle" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"

  ; Terminate only running processes inside $INSTDIR right before replacing files.
  !insertmacro KILL_RUNNING

  ; Remove legacy WebView/Node/debug files if upgrading over an older folder.
  RMDir /r "$INSTDIR\app"
  RMDir /r "$INSTDIR\node"
  Delete "$INSTDIR\Microsoft.Web.WebView2*.dll"
  Delete "$INSTDIR\wiggle-ui.exe"
  Delete "$INSTDIR\Tervixa Wiggle.exe.old-launcher"
  ClearErrors

  File /r /x "*.WebView2" /x "*.log" "stage\*.*"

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

  Delete "$DESKTOP\Wiggle.lnk"
  Delete "$DESKTOP\wigglecode.lnk"
  Delete "$DESKTOP\Tervixa Wiggle.lnk"
  RMDir /r "$SMPROGRAMS\Wiggle"
  RMDir /r "$SMPROGRAMS\wigglecode"
  RMDir /r "$SMPROGRAMS\Tervixa Wiggle"

  RMDir /r "$INSTDIR"

  DeleteRegKey HKCU "${UNINST_KEY}"
  DeleteRegKey HKCU "${UNINST_DATA}"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\wigglecode"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Tervixa Wiggle"

  ; Delete all user app data (settings, chat history, sessions, memory, engine data, caches)
  RMDir /r "$PROFILE\.wiggle"
  RMDir /r "$LOCALAPPDATA\Wiggle"
  RMDir /r "$LOCALAPPDATA\wigglecode"
  RMDir /r "$LOCALAPPDATA\Tervixa Wiggle"
  RMDir /r "$LOCALAPPDATA\TervixaWiggle"
  RMDir /r "$APPDATA\Wiggle"
  RMDir /r "$APPDATA\wigglecode"
  RMDir /r "$APPDATA\Tervixa Wiggle"
SectionEnd
