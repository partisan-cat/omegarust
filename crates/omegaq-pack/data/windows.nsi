; SPDX-License-Identifier: GPL-3.0-or-later
; The installer of OmegaQ's editor for Windows: for one person, without administrator rights. Made by omegaq-pack, which
; says VERSION, APP (the name), CLASS (of the projects, for Explorer), SOURCE (the folder with the files), ICON, OUT,
; and CUSTOMER if it is a customer's.

Unicode true
!include MUI2.nsh
!include x64.nsh
!include FileFunc.nsh
!include LogicLib.nsh

!define EXE "${APP}.exe"
!define GONE "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP}"
!ifdef CUSTOMER
!define PUBLISHER "${APP}"
!define PROJECT "${APP} project"
!else
!define PUBLISHER "OmegaQ"
!define PROJECT "OmegaQ project"
!endif

Name "${APP}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
InstallDirRegKey HKCU "Software\${APP}" "Folder"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText "${APP} ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "${APP}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey FileDescription "Installs ${APP}"
VIAddVersionKey LegalCopyright "GPL-3.0-or-later"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Var Update

; Windows lets nobody write a program that runs.
!macro WAIT_UNTIL_CLOSED
  StrCpy $1 0
  again:
  IfFileExists "$INSTDIR\${EXE}" 0 closed
  ClearErrors
  FileOpen $0 "$INSTDIR\${EXE}" a
  IfErrors 0 free
  ; the editor has started this, and is just closing
  ${If} $Update == 1
  ${AndIf} $1 < 120
    IntOp $1 $1 + 1
    Sleep 500
    Goto again
  ${EndIf}
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${APP} is open. Close it, then choose Retry." /SD IDCANCEL IDRETRY again
  SetErrorLevel 2
  Quit
  free:
  FileClose $0
  closed:
!macroend

Function .onInit
  ; the editor updates itself with: setup.exe /S /UPDATE
  StrCpy $Update 0
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/UPDATE" $1
  ${IfNot} ${Errors}
    StrCpy $Update 1
  ${EndIf}
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "${APP} needs a 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Section "${APP}" SecProgram
  SectionIn RO
  !insertmacro WAIT_UNTIL_CLOSED
  SetOutPath "$INSTDIR"
  File "${SOURCE}\${EXE}"
  File "${SOURCE}\omegaq.exe"
!ifdef CUSTOMER
  File "${SOURCE}\customer.zip"
!endif
  File "${SOURCE}\LICENSE.txt"
  File "${SOURCE}\THIRD-PARTY.txt"
  File "${SOURCE}\READ ME FIRST.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}"

  WriteRegStr HKCU "Software\${APP}" "Folder" "$INSTDIR"
  WriteRegStr HKCU "${GONE}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${GONE}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${GONE}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${GONE}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${GONE}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${GONE}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${GONE}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${GONE}" "NoModify" 1
  WriteRegDWORD HKCU "${GONE}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${GONE}" "EstimatedSize" $0
SectionEnd

Section "Open .omegaq projects with it" SecProjects
  ; an update changes nothing that somebody has chosen
  ${If} $Update == 1
    Return
  ${EndIf}
  WriteRegStr HKCU "Software\Classes\.omegaq" "" "${CLASS}"
  WriteRegStr HKCU "Software\Classes\${CLASS}" "" "${PROJECT}"
  WriteRegStr HKCU "Software\Classes\${CLASS}\DefaultIcon" "" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "Software\Classes\${CLASS}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  ; Explorer reads it anew
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

Section /o "Shortcut on the desktop" SecDesktop
  CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\${EXE}"
SectionEnd

Function .onInstSuccess
  ${If} $Update == 1
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
FunctionEnd

Function .onInstFailed
  ; what was there is still there
  ${If} $Update == 1
    Exec '"$INSTDIR\${EXE}"'
  ${EndIf}
FunctionEnd

Function un.onInit
  StrCpy $Update 0
FunctionEnd

Section "Uninstall"
  !insertmacro WAIT_UNTIL_CLOSED
  ; one by one: the folder may have files that are not ours
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\omegaq.exe"
!ifdef CUSTOMER
  Delete "$INSTDIR\customer.zip"
!endif
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD-PARTY.txt"
  Delete "$INSTDIR\READ ME FIRST.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}.lnk"
  Delete "$DESKTOP\${APP}.lnk"
  ReadRegStr $0 HKCU "Software\Classes\.omegaq" ""
  StrCmp $0 "${CLASS}" 0 +2
  DeleteRegValue HKCU "Software\Classes\.omegaq" ""
  DeleteRegKey /ifempty HKCU "Software\Classes\.omegaq"
  DeleteRegKey HKCU "Software\Classes\${CLASS}"
  DeleteRegKey HKCU "${GONE}"
  DeleteRegKey HKCU "Software\${APP}"
  ; projects, TMs and the settings in %APPDATA% stay
SectionEnd
