; Установщик Quadro для Windows. Ставится в профиль пользователя, права администратора не нужны.
; Сборка: scripts/pack.sh
Unicode true
ManifestDPIAware true
!include MUI2.nsh
!include LogicLib.nsh
!include x64.nsh
!include WinVer.nsh
!include FileFunc.nsh
!ifndef VER
  !error "Нужна версия: -DVER=1.2.3"
!endif
!define UNROOT "Software\Microsoft\Windows\CurrentVersion\Uninstall"
!define UN "${UNROOT}\QuadroBrowser"
!define EXE "quadro-browser.exe"
!define CL "Software\Clients\StartMenuInternet\QuadroBrowser"
!define WV "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"

Name "Quadro"
BrandingText " "
OutFile "${OUT}"
; Не «Programs\Quadro»: там живёт Quadro VPN.
InstallDir "$LOCALAPPDATA\Programs\Quadro Browser"
InstallDirRegKey HKCU "${UN}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
VIProductVersion "${VER}.0"
VIAddVersionKey /LANG=1049 "ProductName" "Quadro Browser"
VIAddVersionKey /LANG=1049 "FileDescription" "Установка Quadro"
VIAddVersionKey /LANG=1049 "FileVersion" "${VER}"
VIAddVersionKey /LANG=1049 "LegalCopyright" "Quadro"

!define MUI_ICON "../res/quadro.ico"
!define MUI_UNICON "../res/quadro.ico"
!define MUI_BGCOLOR 070A1C
!define MUI_TEXTCOLOR F2F5FF
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "head.bmp"
!define MUI_HEADERIMAGE_BITMAP_STRETCH AspectFitHeight
!define MUI_WELCOMEFINISHPAGE_BITMAP "side.bmp"
!define MUI_INSTFILESPAGE_COLORS "F2F5FF 0A0E26"
!define MUI_INSTFILESPAGE_PROGRESSBAR "smooth"
!define MUI_ABORTWARNING
!define MUI_ABORTWARNING_TEXT "Прервать установку Quadro?"

!define MUI_WELCOMEPAGE_TITLE "Установим Quadro"
!define MUI_WELCOMEPAGE_TEXT "Браузер на движке Chromium: вкладки, инкогнито, загрузки, расширения и защита от рекламы, VPN и прокси.$\r$\n$\r$\nСтавится только для тебя, права администратора не нужны."
!define MUI_PAGE_CUSTOMFUNCTION_SHOW DarkFrame
!insertmacro MUI_PAGE_WELCOME
!define MUI_COMPONENTSPAGE_NODESC
!define MUI_PAGE_CUSTOMFUNCTION_SHOW DarkFrame
!insertmacro MUI_PAGE_COMPONENTS
!define MUI_PAGE_CUSTOMFUNCTION_SHOW DarkFrame
!insertmacro MUI_PAGE_DIRECTORY
!define MUI_PAGE_CUSTOMFUNCTION_SHOW DarkFrame
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "Quadro готов"
!define MUI_FINISHPAGE_TEXT "Ярлык лежит в меню «Пуск». Сделать Quadro браузером по умолчанию можно в «Параметрах» Windows, раздел «Приложения по умолчанию»."
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Открыть Quadro"
!define MUI_PAGE_CUSTOMFUNCTION_SHOW DarkFinish
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"

; Красит окно установщика в цвета Quadro.
Function DarkFrame
  SetCtlColors $HWNDPARENT 0xF2F5FF 0x0A0E26
  FindWindow $0 "#32770" "" $HWNDPARENT
  SetCtlColors $0 0xF2F5FF 0x0A0E26
  System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i 20, *i 1, i 4)'
  ; Подписи и рамки внутри страницы
  StrCpy $1 0
  ${Do}
    FindWindow $1 "" "" $0 $1
    ${If} $1 = 0
      ${ExitDo}
    ${EndIf}
    System::Call 'user32::GetClassName(p $1, t .r2, i 64)'
    ${If} $2 == "Static"
    ${OrIf} $2 == "Button"
      System::Call 'uxtheme::SetWindowTheme(p $1, w " ", w " ")'
      SetCtlColors $1 0xF2F5FF 0x0A0E26
    ${ElseIf} $2 == "Edit"
    ${OrIf} $2 == "SysListView32"
      SetCtlColors $1 0xF2F5FF 0x12183A
    ${ElseIf} $2 == "SysTreeView32"
      SendMessage $1 0x111D 0 0x3A1812 ; TVM_SETBKCOLOR
      SendMessage $1 0x111E 0 0xFFF5F2 ; TVM_SETTEXTCOLOR
    ${EndIf}
  ${Loop}
FunctionEnd
Function DarkFinish
  Call DarkFrame
  SetCtlColors $mui.FinishPage 0xF2F5FF 0x070A1C
  SetCtlColors $mui.FinishPage.Title 0xF2F5FF 0x070A1C
  SetCtlColors $mui.FinishPage.Text 0xF2F5FF 0x070A1C
  SetCtlColors $mui.FinishPage.Run 0xF2F5FF 0x070A1C
FunctionEnd

; Обновление из браузера: /S /UPDATE, а с /REOPEN ещё и открыть его обратно.
Var Update
Var Reopen

Function .onInit
  StrCpy $Update 0
  StrCpy $Reopen 0
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/UPDATE" $1
  ${IfNot} ${Errors}
    StrCpy $Update 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $0 "/REOPEN" $1
  ${IfNot} ${Errors}
    StrCpy $Reopen 1
  ${EndIf}
  ClearErrors
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "Quadro работает на 64-разрядной Windows 10 и новее."
    Abort
  ${EndIf}
FunctionEnd

; Пока браузер открыт, его файл заменить нельзя.
!macro CLOSE_APP un
Function ${un}CloseApp
  retry:
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    ClearErrors
    FileOpen $0 "$INSTDIR\${EXE}" a
    ${If} ${Errors}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Quadro открыт. Закрой все его окна и нажми «Повтор»." /SD IDCANCEL IDRETRY retry
      Abort
    ${EndIf}
    FileClose $0
  ${EndIf}
FunctionEnd
!macroend
!insertmacro CLOSE_APP ""
!insertmacro CLOSE_APP "un."

; Версии 0.1.x ставились в «Programs\Quadro», то есть в папку Quadro VPN, и могли его
; заменить. Убираем только своё; файлы и настройки VPN не трогаем.
Function CleanOld
  StrCpy $9 "$LOCALAPPDATA\Programs\Quadro"
  ${IfNot} ${FileExists} "$9\WebView2Loader.dll"
    Return
  ${EndIf}
  ; Удаляем программу, только если её версия точно 0.1.x, то есть это старый браузер.
  ; VPN, поставленный обратно, и любой непонятный файл остаются на месте.
  StrCpy $2 "keep"
  ${If} ${FileExists} "$9\quadro.exe"
    StrCpy $0 ""
    ClearErrors
    GetDLLVersion "$9\quadro.exe" $0 $1
    ${IfNot} ${Errors}
    ${AndIf} $0 == "1" ; старшее слово 0, младшее 1
      StrCpy $2 "old"
    ${EndIf}
  ${EndIf}
  ${If} $2 == "old"
    old:
    ClearErrors
    FileOpen $0 "$9\quadro.exe" a
    ${If} ${Errors}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Открыт старый Quadro. Закрой все его окна и нажми «Повтор»." /SD IDCANCEL IDRETRY old
      Abort
    ${EndIf}
    FileClose $0
    Delete "$9\quadro.exe"
    Delete "$9\uninstall.exe"
    Delete "$SMPROGRAMS\Quadro.lnk"
    Delete "$DESKTOP\Quadro.lnk"
    ReadRegStr $0 HKCU "${UNROOT}\Quadro" "DisplayVersion"
    StrCpy $0 $0 4
    ${If} $0 == "0.1."
      DeleteRegKey HKCU "${UNROOT}\Quadro"
    ${EndIf}
  ${EndIf}
  Delete "$9\WebView2Loader.dll"
  Delete "$9\LICENSE"
  Delete "$9\licenses\LICENSE-*.txt"
  RMDir "$9\licenses"
  RMDir "$9"
  DeleteRegKey HKCU "Software\Clients\StartMenuInternet\Quadro"
  DeleteRegKey HKCU "Software\Classes\QuadroHTML"
  DeleteRegValue HKCU "Software\RegisteredApplications" "Quadro"
  ${If} $2 == "old"
  ${AndIf} ${FileExists} "$9\bin\xray.exe"
    MessageBox MB_YESNO|MB_ICONQUESTION "Прошлая версия браузера заменила собой Quadro VPN. Его серверы и настройки целы, нужно только поставить программу заново.$\r$\n$\r$\nОткрыть страницу загрузки Quadro VPN?" /SD IDNO IDNO skip
      ExecShell "open" "https://github.com/n1lesoff/Quadro/releases/latest"
    skip:
  ${EndIf}
FunctionEnd

Function HasWebView2 ; $0 = версия или пусто
  SetRegView 32
  ReadRegStr $0 HKLM "SOFTWARE\Microsoft\EdgeUpdate\Clients\${WV}" "pv"
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    ReadRegStr $0 HKCU "Software\Microsoft\EdgeUpdate\Clients\${WV}" "pv"
  ${EndIf}
  ${If} $0 == "0.0.0.0"
    StrCpy $0 ""
  ${EndIf}
  SetRegView 64
FunctionEnd

Section "Quadro" SecMain
  SectionIn RO
  SetRegView 64
  ${If} $Update = 1
    ; Браузер ещё закрывается: ждём до 30 секунд, не спрашивая.
    StrCpy $1 0
    ${Do}
      ClearErrors
      FileOpen $0 "$INSTDIR\${EXE}" a
      ${IfNot} ${Errors}
        FileClose $0
        ${ExitDo}
      ${EndIf}
      IntOp $1 $1 + 1
      Sleep 500
    ${LoopUntil} $1 >= 60
  ${EndIf}
  Call CloseApp
  Call CleanOld
  SetOutPath "$INSTDIR"
  File "${BIN}/quadro-browser.exe"
  File "${BIN}/WebView2Loader.dll"
  File "../LICENSE"
  SetOutPath "$INSTDIR\bin"
  File "${BIN}/bin/xray.exe"
  File "${BIN}/bin/geoip.dat"
  File "${BIN}/bin/geosite.dat"
  SetOutPath "$INSTDIR\licenses"
  File "${BIN}/licenses/LICENSE-Xray.txt"
  File "../ui/fonts/LICENSE-*.txt"
  SetOutPath "$INSTDIR"

  ; Движок. В Windows 11 он уже есть, в Windows 10 почти всегда.
  Call HasWebView2
  ${If} $0 == ""
    DetailPrint "Скачиваю движок Microsoft WebView2…"
    InitPluginsDir
    ; Запускаем файл, только если его подписала Microsoft.
    nsExec::ExecToLog `powershell -NoProfile -ExecutionPolicy Bypass -Command "$$ErrorActionPreference='Stop'; [Net.ServicePointManager]::SecurityProtocol='Tls12'; $$f='$PLUGINSDIR\wv2.exe'; Invoke-WebRequest -UseBasicParsing 'https://go.microsoft.com/fwlink/p/?LinkId=2124703' -OutFile $$f; $$s=Get-AuthenticodeSignature $$f; if($$s.Status -ne 'Valid' -or $$s.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation'){exit 3}; exit (Start-Process $$f '/silent /install' -Wait -PassThru).ExitCode"`
    Pop $1
    Call HasWebView2
    ${If} $0 == ""
      MessageBox MB_ICONEXCLAMATION "Движок WebView2 не установился. Проверь интернет и запусти установку ещё раз или поставь его с сайта Microsoft." /SD IDOK
    ${EndIf}
  ${EndIf}

  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Quadro Browser.lnk" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${UN}" "DisplayName" "Quadro Browser"
  WriteRegStr HKCU "${UN}" "DisplayVersion" "${VER}"
  WriteRegStr HKCU "${UN}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${UN}" "Publisher" "Quadro"
  WriteRegStr HKCU "${UN}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UN}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UN}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UN}" "NoModify" 1
  WriteRegDWORD HKCU "${UN}" "NoRepair" 1
  SectionGetSize ${SecMain} $0
  WriteRegDWORD HKCU "${UN}" "EstimatedSize" $0

  ; Чтобы Quadro появился в списке браузеров по умолчанию.
  WriteRegStr HKCU "Software\Classes\QuadroBrowserHTML" "" "Quadro"
  WriteRegStr HKCU "Software\Classes\QuadroBrowserHTML" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\QuadroBrowserHTML\DefaultIcon" "" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "Software\Classes\QuadroBrowserHTML\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  WriteRegStr HKCU "${CL}" "" "Quadro Browser"
  WriteRegStr HKCU "${CL}\DefaultIcon" "" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "${CL}\shell\open\command" "" '"$INSTDIR\${EXE}"'
  WriteRegStr HKCU "${CL}\Capabilities" "ApplicationName" "Quadro Browser"
  WriteRegStr HKCU "${CL}\Capabilities" "ApplicationDescription" "Браузер Quadro"
  WriteRegStr HKCU "${CL}\Capabilities" "ApplicationIcon" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "${CL}\Capabilities\URLAssociations" "http" "QuadroBrowserHTML"
  WriteRegStr HKCU "${CL}\Capabilities\URLAssociations" "https" "QuadroBrowserHTML"
  WriteRegStr HKCU "${CL}\Capabilities\FileAssociations" ".html" "QuadroBrowserHTML"
  WriteRegStr HKCU "${CL}\Capabilities\FileAssociations" ".htm" "QuadroBrowserHTML"
  WriteRegStr HKCU "Software\RegisteredApplications" "Quadro Browser" "${CL}\Capabilities"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

Section "Ярлык на рабочем столе"
  ; Убранный ярлык обновление не возвращает.
  ${If} $Update = 1
    Return
  ${EndIf}
  CreateShortcut "$DESKTOP\Quadro Browser.lnk" "$INSTDIR\${EXE}"
SectionEnd

Section "-Reopen"
  ${If} $Reopen = 1
    Exec '"$INSTDIR\${EXE}" --again'
  ${EndIf}
SectionEnd

Section "Uninstall"
  SetRegView 64
  Call un.CloseApp
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\bin\xray.exe"
  Delete "$INSTDIR\bin\geoip.dat"
  Delete "$INSTDIR\bin\geosite.dat"
  RMDir "$INSTDIR\bin"
  Delete "$INSTDIR\licenses\LICENSE-*.txt"
  RMDir "$INSTDIR\licenses"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Quadro Browser.lnk"
  Delete "$DESKTOP\Quadro Browser.lnk"
  DeleteRegKey HKCU "${UN}"
  DeleteRegKey HKCU "${CL}"
  DeleteRegKey HKCU "Software\Classes\QuadroBrowserHTML"
  DeleteRegValue HKCU "Software\RegisteredApplications" "Quadro Browser"
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 "Удалить и твои данные: закладки, историю, пароли, расширения?" /SD IDNO IDNO keep
    RMDir /r "$LOCALAPPDATA\Quadro"
  keep:
SectionEnd
