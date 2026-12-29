; Compiled in the staging directory. Only the verified package files are
; installed, and uninstall removes each of them by name.
Unicode true
RequestExecutionLevel user
SetCompressor /SOLID lzma
SetCompressorDictSize 32
ManifestDPIAware true
!include "MUI2.nsh"
!include "x64.nsh"
!include "version.nsh"
!define REGKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Wrenna"
Name "Wrenna"
OutFile "Wrenna.exe"
InstallDir "$LOCALAPPDATA\Programs\Wrenna"
BrandingText "Wrenna ${VERSION}   /   ${ARCH}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Wrenna"
VIAddVersionKey "FileDescription" "Wrenna desktop installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Wrenna contributors"
!define MUI_ICON "wrenna.ico"
!define MUI_UNICON "wrenna.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "Install Wrenna ${VERSION} for this account. Close any running copy before continuing. Your projects and profile will be preserved."
!define MUI_FINISHPAGE_RUN "$INSTDIR\wrenna.exe"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "This version requires a 64-bit edition of Windows." /SD IDOK
    Abort
  ${EndIf}
  !if "${ARCH}" == "arm64"
    ${IfNot} ${IsNativeARM64}
      MessageBox MB_OK|MB_ICONSTOP "Choose the Windows x64 installer for this PC." /SD IDOK
      Abort
    ${EndIf}
  !endif
  SetRegView 64
FunctionEnd

Section "Wrenna"
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  SetOverwrite on
  !include "payload.nsh"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Wrenna.lnk" "$INSTDIR\wrenna.exe"
  WriteRegStr HKCU "${REGKEY}" "DisplayName" "Wrenna"
  WriteRegStr HKCU "${REGKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${REGKEY}" "Publisher" "Wrenna contributors"
  WriteRegStr HKCU "${REGKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${REGKEY}" "DisplayIcon" "$INSTDIR\wrenna.exe,0"
  WriteRegStr HKCU "${REGKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${REGKEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${REGKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${REGKEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${REGKEY}" "EstimatedSize" ${SIZE_KIB}
SectionEnd

Section "Uninstall"
  SetRegView 64
  SetShellVarContext current
  ReadRegStr $0 HKCU "${REGKEY}" "InstallLocation"
  ${If} $0 == $INSTDIR
    Delete "$SMPROGRAMS\Wrenna.lnk"
    DeleteRegKey HKCU "${REGKEY}"
  ${EndIf}
  !include "uninstall.nsh"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
