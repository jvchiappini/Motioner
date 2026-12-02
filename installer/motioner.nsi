; Motioner installer (NSIS 3, Unicode, per-user).
;
; Build with scripts/package.py, which passes /DVERSION, /DSTAGE_DIR and
; /DOUT_FILE.  The installer writes only under %LOCALAPPDATA%\Programs\Motioner,
; the Start menu and HKCU; it needs no elevation.  The uninstaller removes the
; application and its shortcuts and never touches a user project: projects
; live outside the install directory (Documents by default) and are opened by
; path.

!ifndef VERSION
  !define VERSION "0.0.0"
!endif
!ifndef STAGE_DIR
  !error "STAGE_DIR is required (run scripts/package.py)"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "motioner-${VERSION}-setup.exe"
!endif

Unicode true
Name "Motioner ${VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\Motioner"
InstallDirRegKey HKCU "Software\Motioner" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show
ShowUninstDetails show

Page directory
Page instfiles

UninstPage uninstConfirm
UninstPage instfiles

Section "Motioner (required)" SecMain
  SetOutPath "$INSTDIR"
  File /r "${STAGE_DIR}\*.*"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateDirectory "$SMPROGRAMS\Motioner"
  CreateShortcut "$SMPROGRAMS\Motioner\Motioner.lnk" "$INSTDIR\motioner.exe"
  CreateShortcut "$SMPROGRAMS\Motioner\Uninstall Motioner.lnk" "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "Software\Motioner" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Motioner" "Version" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Motioner" "DisplayName" "Motioner ${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Motioner" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Motioner" "Publisher" "Motioner"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Motioner" "DisplayIcon" "$INSTDIR\motioner.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Motioner" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Motioner" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Motioner" "NoRepair" 1
SectionEnd

Section "File associations" SecAssoc
  ; .motioner is a project folder, .motion a loose program.  Both open the
  ; same binary with the path as the first argument.
  WriteRegStr HKCU "Software\Classes\.motioner" "" "Motioner.Project"
  WriteRegStr HKCU "Software\Classes\Motioner.Project" "" "Motioner project"
  WriteRegStr HKCU "Software\Classes\Motioner.Project\DefaultIcon" "" "$INSTDIR\motioner.exe,0"
  WriteRegStr HKCU "Software\Classes\Motioner.Project\shell\open\command" "" '"$INSTDIR\motioner.exe" "%1"'

  WriteRegStr HKCU "Software\Classes\.motion" "" "Motioner.Program"
  WriteRegStr HKCU "Software\Classes\Motioner.Program" "" "Motioner program"
  WriteRegStr HKCU "Software\Classes\Motioner.Program\DefaultIcon" "" "$INSTDIR\motioner.exe,0"
  WriteRegStr HKCU "Software\Classes\Motioner.Program\shell\open\command" "" '"$INSTDIR\motioner.exe" "%1"'
SectionEnd

Section "Uninstall"
  ; User projects are never under $INSTDIR by default; this uninstaller only
  ; removes the application files.  A project saved inside the install
  ; directory is the one case where the user must move it first.
  Delete "$INSTDIR\uninstall.exe"
  RMDir /r "$INSTDIR"

  Delete "$SMPROGRAMS\Motioner\Motioner.lnk"
  Delete "$SMPROGRAMS\Motioner\Uninstall Motioner.lnk"
  RMDir "$SMPROGRAMS\Motioner"

  DeleteRegKey HKCU "Software\Classes\Motioner.Project"
  DeleteRegKey HKCU "Software\Classes\Motioner.Program"
  DeleteRegKey HKCU "Software\Classes\.motioner"
  DeleteRegKey HKCU "Software\Classes\.motion"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Motioner"
  DeleteRegKey HKCU "Software\Motioner"
SectionEnd
