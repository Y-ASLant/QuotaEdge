Unicode True
VIProductVersion "1.4.0.0"
VIAddVersionKey "ProductName" "Quota Edge"
VIAddVersionKey "ProductVersion" "1.4.0"
VIAddVersionKey "FileVersion" "1.4.0"
VIAddVersionKey "FileDescription" "Quota Edge for Windows x64"
VIAddVersionKey "LegalCopyright" "Quota Edge contributors"
!include "MUI2.nsh"
!include "x64.nsh"
Name "Quota Edge"
OutFile "QuotaEdge-1.4.0-x64-Setup.exe"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Quota Edge"
SetCompressor /SOLID lzma
ShowInstDetails show
!define REGKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\QuotaEdge"
!define MUI_FINISHPAGE_RUN "$INSTDIR\quota-edge.exe"
!define MUI_FINISHPAGE_TEXT "已安装 Quota Edge。请先安装并登录 Codex，程序会自动读取账户的周额度。双击悬浮窗查看用量分析。本机记录与智能提醒默认开启，可在右键菜单的「用量与提醒」中关闭。"
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_OK "需要 64 位 Windows。"
    Abort
  ${EndIf}
  FindWindow $0 "QuotaEdge1" "Quota Edge"
  StrCmp $0 0 done
  MessageBox MB_OK "请先从托盘退出 Quota Edge，再运行安装包。" /SD IDOK
  Abort
  done:
FunctionEnd

Section
  SetOutPath "$INSTDIR"
  File "target\release\quota-edge.exe"
  File "LICENSE"
  File "THIRD-PARTY-NOTICES.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Quota Edge.lnk" "$INSTDIR\quota-edge.exe"
  WriteRegStr HKCU "${REGKEY}" "DisplayName" "Quota Edge"
  WriteRegStr HKCU "${REGKEY}" "Publisher" "zaixsen"
  WriteRegStr HKCU "${REGKEY}" "DisplayVersion" "1.4.0"
  WriteRegStr HKCU "${REGKEY}" "DisplayIcon" "$INSTDIR\quota-edge.exe"
  WriteRegStr HKCU "${REGKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${REGKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${REGKEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  FindWindow $0 "QuotaEdge1" "Quota Edge"
  StrCmp $0 0 stopped
  MessageBox MB_OK "请先从托盘退出 Quota Edge，再卸载。" /SD IDOK
  Abort
  stopped:
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Quota Edge"
  StrCmp $0 '"$INSTDIR\quota-edge.exe"' 0 +2
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Quota Edge"
  Delete "$SMPROGRAMS\Quota Edge.lnk"
  Delete "$INSTDIR\quota-edge.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${REGKEY}"
SectionEnd
