; Windows installer for Periscope, built by packaging/build-win.sh, which
; defines VERSION, BIN_DIR, ROOT and OUT.
;
; Purpose: Install periscope.exe beside the e200 toolchain.
; Rationale: The uninstaller names each file it removes, so a folder that also holds the toolchain is left in place.
; Constraints: Silent install is setup.exe /S [/D=C:\some\folder]
; Reference: Req: SSS-072, plans/20261231_202833_github-actions-deb-and-windows-exe.md
; Reference: Req: SRS-019, plans/20261231_202833_github-actions-deb-and-windows-exe.md

Unicode true
SetCompressor /SOLID lzma
!include MUI2.nsh

!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Periscope"

Name "Periscope ${VERSION}"
OutFile "${OUT}"
InstallDir "C:\e200-toolchain"
; Folders below C:\ are writable without elevation by default.
RequestExecutionLevel user

VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "Periscope"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey FileDescription "Periscope installer for LLDB debugging of DEVKIT-MPC5744P firmware in the linked e200-rs simulator"
VIAddVersionKey LegalCopyright "MIT License"

!define MUI_FINISHPAGE_RUN "$INSTDIR\bin\periscope.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Start Periscope"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Install"
  ClearErrors
  SetOutPath "$INSTDIR\bin"
  File "${BIN_DIR}\periscope.exe"
  WriteUninstaller "$INSTDIR\bin\periscope-uninstall.exe"
  IfErrors 0 +3
    SetErrorLevel 2
    Abort "Could not write to $INSTDIR. Close Periscope, check the folder's permissions and try again."

  CreateDirectory "$SMPROGRAMS"
  CreateShortcut "$SMPROGRAMS\Periscope.lnk" "$INSTDIR\bin\periscope.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Periscope"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\bin\periscope.exe"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\bin\periscope-uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\bin\periscope-uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  SetOutPath "$TEMP"
  Delete "$INSTDIR\bin\periscope.exe"
  Delete "$INSTDIR\bin\periscope-uninstall.exe"
  RMDir "$INSTDIR\bin"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Periscope.lnk"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
