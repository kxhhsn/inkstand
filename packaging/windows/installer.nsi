; The installer for Windows 10 and 11, made by scripts/package_windows.sh.
; It works without an administrator and only changes things of its own user.
Unicode true
!include MUI2.nsh
!include LogicLib.nsh
!include WinVer.nsh
!include x64.nsh
!include FileFunc.nsh

!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Inkstand"
!define PROGRAM "Inkstand.exe"

Name "砚屏"
OutFile "${OUT}"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Inkstand"
InstallDirRegKey HKCU "${KEY}" "InstallLocation"
SetCompressor /SOLID lzma
ManifestDPIAware true
ManifestSupportedOS Win10
BrandingText "砚屏 ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "砚屏"
VIAddVersionKey "FileDescription" "砚屏安装程序"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "Inkstand contributors, GPL-3.0"

!define MUI_ICON "${SOURCE}\assets\icon\inkstand.ico"
!define MUI_UNICON "${SOURCE}\assets\icon\inkstand.ico"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\${PROGRAM}"
!define MUI_FINISHPAGE_RUN_TEXT "打开砚屏"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Function .onInit
  ${IfNot} ${AtLeastWin10}
  ${OrIfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "砚屏需要 64 位的 Windows 10 或 11。" /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Section
  ; The new program ends a running one, wherever that was started from.
  InitPluginsDir
  File "/oname=$PLUGINSDIR\new.exe" "${BUILT}"
  DetailPrint "正在结束旧版本…"
  nsExec::Exec '"$PLUGINSDIR\new.exe" quit'
  Pop $0
  SetOutPath "$INSTDIR"
  replace:
  ClearErrors
  CopyFiles /SILENT "$PLUGINSDIR\new.exe" "$INSTDIR\${PROGRAM}"
  ${If} ${Errors}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "无法替换 $INSTDIR\${PROGRAM}。请退出砚屏后重试。" /SD IDCANCEL IDRETRY replace
    Abort "安装没有完成。"
  ${EndIf}
  File "${SOURCE}\LICENSE"
  File "${LICENSES}"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortCut "$SMPROGRAMS\砚屏 Inkstand.lnk" "$INSTDIR\${PROGRAM}"
  WriteRegStr HKCU "${KEY}" "DisplayName" "砚屏 Inkstand"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\${PROGRAM}"
  WriteRegStr HKCU "${KEY}" "Publisher" "Inkstand contributors"
  WriteRegStr HKCU "${KEY}" "URLInfoAbout" "https://github.com/kxhhsn/inkstand"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" $0
SectionEnd

; An update that the program itself has started opens the new version, or the
; old one again if something went wrong.
!macro OpenAfterUpdate
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/UPDATE" $1
  ${IfNot} ${Errors}
    Exec '"$INSTDIR\${PROGRAM}"'
  ${EndIf}
!macroend

Function .onInstSuccess
  !insertmacro OpenAfterUpdate
FunctionEnd

Function .onInstFailed
  !insertmacro OpenAfterUpdate
FunctionEnd

Section "Uninstall"
  nsExec::Exec '"$INSTDIR\${PROGRAM}" quit'
  Pop $0
  ; Remotes that only this program could read become keyboards again. Windows
  ; asks for permission if there is one.
  ${IfNot} ${Silent}
    ExecWait '"$INSTDIR\${PROGRAM}" before-uninstall'
  ${EndIf}
  Delete "$INSTDIR\${PROGRAM}"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD-PARTY-LICENSES.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\砚屏 Inkstand.lnk"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Inkstand"
  DeleteRegKey HKCU "${KEY}"
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "同时删除设置、记忆和密钥？重新安装后将无法恢复。" /SD IDNO IDNO done
  RMDir /r "$APPDATA\Inkstand"
  done:
SectionEnd
