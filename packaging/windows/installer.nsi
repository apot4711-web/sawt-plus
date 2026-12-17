; Sawt+ Windows NSIS installer (per-user, no admin required for Sawt+ itself).
; Requirements page offers optional, consent-based downloads from official
; Google and VB-Audio hosts via the hidden `sawt.exe setup` helper. VB-CABLE
; elevates only through the helper's visible UAC prompt.

Unicode true
RequestExecutionLevel user

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "nsDialogs.nsh"
!include "FileFunc.nsh"

!ifndef VERSION
  !define VERSION "3.0.0"
!endif
!ifndef PAYLOAD_DIR
  !define PAYLOAD_DIR "../../dist/windows/.stage"
!endif
!ifndef OUTFILE
  !define OUTFILE "../../dist/windows/sawt-plus-windows-x86_64-setup.exe"
!endif

!define APP_NAME "Sawt+ (صوت+)"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SawtPlus"
!define RUN_KEY "Software\Microsoft\Windows\CurrentVersion\Run"
!define RUN_VALUE "Sawt+"
!define PLATFORM_TOOLS_URL "https://developer.android.com/tools/releases/platform-tools"
!define ANDROID_TERMS_URL "https://developer.android.com/studio/terms"
!define VBCABLE_URL "https://vb-audio.com/Cable/"

Name "${APP_NAME}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\SawtPlus"
InstallDirRegKey HKCU "${UNINSTALL_KEY}" "InstallLocation"
Icon "${PAYLOAD_DIR}/sawt-plus.ico"
UninstallIcon "${PAYLOAD_DIR}/sawt-plus.ico"
ShowInstDetails show
ShowUninstDetails show

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP_NAME}"
VIAddVersionKey "CompanyName" "Sawt+"
VIAddVersionKey "FileDescription" "Sawt+ (صوت+) installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "GPLv3"

!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
Page custom RequirementsPageCreate RequirementsPageLeave
Page custom FailurePageCreate FailurePageLeave
!insertmacro MUI_PAGE_INSTFILES

!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "تشغيل صوت+ الآن"
!define MUI_FINISHPAGE_RUN_FUNCTION LaunchSawt
!define MUI_FINISHPAGE_TEXT "تم تثبيت صوت+. قد يتطلب مثبّت VB-CABLE إعادة تشغيل ويندوز.$\r$\nإغلاق صفحة الواجهة لا يوقف الخدمة."
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Arabic"

; ---------------------------------------------------------------------------
; Variables
; ---------------------------------------------------------------------------

Var UsbPresent
Var VbPresent
Var UsbCheck
Var VbCheck
Var TermsCheck
Var TermsLink
Var ProgressLabel
Var UsbResult
Var UsbErr
Var UsbDetail
Var VbResult
Var VbErr
Var VbDetail
Var WantUsb
Var WantVb
Var RetryUsb
Var RetryVb
Var HasFailure
Var FailureReason
Var FailureReasonLabel
Var FailureStepsLabel
Var RetryStatusLabel
Var ManualBtn
Var RetryBtn
Var ContinueBtn

; ---------------------------------------------------------------------------
; Helpers
; ---------------------------------------------------------------------------

Function RunSetupCheck
  StrCpy $UsbPresent "missing"
  StrCpy $VbPresent "missing"
  Delete "$PLUGINSDIR\check.txt"
  nsExec::ExecToLog '"$PLUGINSDIR\sawt-setup.exe" setup check --app-dir "$INSTDIR" --result-file "$PLUGINSDIR\check.txt"'
  Pop $0
  ClearErrors
  FileOpen $0 "$PLUGINSDIR\check.txt" r
  ${If} ${Errors}
    Return
  ${EndIf}
  check_read_loop:
    ClearErrors
    FileRead $0 $1
    ${If} ${Errors}
      Goto check_read_done
    ${EndIf}
    StrCpy $3 "0"
  check_strip_loop:
    StrCpy $2 $1 1 -1
    ${If} $2 == "$\n"
    ${OrIf} $2 == "$\r"
      StrCpy $1 $1 -1
      IntOp $3 $3 + 1
      ${If} $3 < "4"
        Goto check_strip_loop
      ${EndIf}
    ${EndIf}
    ${If} $1 == "usb=present"
      StrCpy $UsbPresent "present"
    ${ElseIf} $1 == "usb=missing"
      StrCpy $UsbPresent "missing"
    ${ElseIf} $1 == "vbcable=present"
      StrCpy $VbPresent "present"
    ${ElseIf} $1 == "vbcable=missing"
      StrCpy $VbPresent "missing"
    ${EndIf}
    Goto check_read_loop
  check_read_done:
    FileClose $0
FunctionEnd

Function RunSetupApply
  Delete "$PLUGINSDIR\apply-result.txt"
  nsExec::ExecToLog '"$PLUGINSDIR\sawt-setup.exe" setup apply --app-dir "$INSTDIR" --usb $WantUsb --vbcable $WantVb --result-file "$PLUGINSDIR\apply-result.txt" --resume'
  Pop $0
  StrCpy $UsbResult "not_requested"
  StrCpy $UsbErr ""
  StrCpy $UsbDetail ""
  StrCpy $VbResult "not_requested"
  StrCpy $VbErr ""
  StrCpy $VbDetail ""
  ClearErrors
  FileOpen $0 "$PLUGINSDIR\apply-result.txt" r
  ${If} ${Errors}
    ${If} $WantUsb == "1"
      StrCpy $UsbResult "failed"
      StrCpy $UsbDetail "setup helper did not write a result file"
    ${EndIf}
    ${If} $WantVb == "1"
      StrCpy $VbResult "failed"
      StrCpy $VbDetail "setup helper did not write a result file"
    ${EndIf}
    Return
  ${EndIf}
  apply_read_loop:
    ClearErrors
    FileRead $0 $1
    ${If} ${Errors}
      Goto apply_read_done
    ${EndIf}
    StrCpy $3 "0"
  apply_strip_loop:
    StrCpy $2 $1 1 -1
    ${If} $2 == "$\n"
    ${OrIf} $2 == "$\r"
      StrCpy $1 $1 -1
      IntOp $3 $3 + 1
      ${If} $3 < "4"
        Goto apply_strip_loop
      ${EndIf}
    ${EndIf}
    ${If} $1 == "usb=ok"
      StrCpy $UsbResult "ok"
    ${ElseIf} $1 == "usb=failed"
      StrCpy $UsbResult "failed"
    ${ElseIf} $1 == "usb=not_requested"
      StrCpy $UsbResult "not_requested"
    ${ElseIf} $1 == "vbcable=ok"
      StrCpy $VbResult "ok"
    ${ElseIf} $1 == "vbcable=failed"
      StrCpy $VbResult "failed"
    ${ElseIf} $1 == "vbcable=not_requested"
      StrCpy $VbResult "not_requested"
    ${ElseIf} $1 == "vbcable=launched"
      StrCpy $VbResult "launched"
    ${ElseIf} $1 == "vbcable=reboot_required"
      StrCpy $VbResult "ok"
    ${Else}
      StrCpy $2 $1 10
      ${If} $2 == "usb_error="
        StrCpy $UsbErr $1 "" 10
      ${Else}
        StrCpy $2 $1 11
        ${If} $2 == "usb_detail="
          StrCpy $UsbDetail $1 "" 11
        ${Else}
          StrCpy $2 $1 14
          ${If} $2 == "vbcable_error="
            StrCpy $VbErr $1 "" 14
          ${Else}
            StrCpy $2 $1 15
            ${If} $2 == "vbcable_detail="
              StrCpy $VbDetail $1 "" 15
            ${EndIf}
          ${EndIf}
        ${EndIf}
      ${EndIf}
    ${EndIf}
    Goto apply_read_loop
  apply_read_done:
    FileClose $0
FunctionEnd

Function BuildFailureReason
  StrCpy $FailureReason ""
  ${If} $UsbResult == "failed"
    StrCpy $FailureReason "أدوات USB (Platform-Tools): "
    ${If} $UsbErr == "usb_network"
      StrCpy $FailureReason "$FailureReason تعذّر الاتصال بخوادم Google لتنزيل أدوات USB. تحقّق من اتصالك بالإنترنت ثم أعد المحاولة."
    ${ElseIf} $UsbErr == "usb_integrity"
      StrCpy $FailureReason "$FailureReason فشل التحقق من سلامة ملف أدوات USB؛ لم يتم تثبيت الملفات."
    ${ElseIf} $UsbErr == "usb_structure"
      StrCpy $FailureReason "$FailureReason ملف أدوات USB غير صالح أو ناقص."
    ${ElseIf} $UsbErr == "usb_extract"
      StrCpy $FailureReason "$FailureReason تعذّر فك ضغط أدوات USB."
    ${ElseIf} $UsbErr == "usb_write"
      StrCpy $FailureReason "$FailureReason تعذّر حفظ أدوات USB في مجلد التثبيت."
    ${Else}
      StrCpy $FailureReason "$FailureReason حدث خطأ غير معروف أثناء تجهيز أدوات USB."
    ${EndIf}
    ${If} $UsbDetail != ""
      StrCpy $FailureReason "$FailureReason$\r$\n$UsbDetail"
    ${EndIf}
  ${EndIf}
  ${If} $VbResult == "failed"
    ${If} $FailureReason != ""
      StrCpy $FailureReason "$FailureReason$\r$\n"
    ${EndIf}
    StrCpy $FailureReason "$FailureReason VB-CABLE: "
    ${If} $VbErr == "vbcable_page"
      StrCpy $FailureReason "$FailureReason تعذّر فتح صفحة VB-Audio الرسمية."
    ${ElseIf} $VbErr == "vbcable_network"
      StrCpy $FailureReason "$FailureReason تعذّر تنزيل VB-CABLE من خوادم VB-Audio."
    ${ElseIf} $VbErr == "vbcable_structure"
      StrCpy $FailureReason "$FailureReason ملف VB-CABLE غير صالح أو ناقص."
    ${ElseIf} $VbErr == "vbcable_signature"
      StrCpy $FailureReason "$FailureReason فشل التحقق من توقيع مثبّت VB-CABLE؛ لم يتم تشغيله."
    ${ElseIf} $VbErr == "vbcable_launch"
      StrCpy $FailureReason "$FailureReason تعذّر تشغيل مثبّت VB-CABLE."
    ${ElseIf} $VbErr == "vbcable_uac_cancelled"
      StrCpy $FailureReason "$FailureReason أُلغي طلب صلاحيات المسؤول؛ لم يُثبّت VB-CABLE."
    ${ElseIf} $VbErr == "vbcable_failed"
      StrCpy $FailureReason "$FailureReason لم يكتمل تثبيت VB-CABLE بنجاح."
    ${Else}
      StrCpy $FailureReason "$FailureReason حدث خطأ غير معروف أثناء تجهيز VB-CABLE."
    ${EndIf}
    ${If} $VbDetail != ""
      StrCpy $FailureReason "$FailureReason$\r$\n$VbDetail"
    ${EndIf}
  ${EndIf}
FunctionEnd

; ---------------------------------------------------------------------------
; Init: extract helper binary and probe current requirements
; ---------------------------------------------------------------------------

Function LaunchSawt
  ExecShell "open" "$INSTDIR\sawt-launch.exe"
FunctionEnd

Function un.onInit
  SetShellVarContext current
FunctionEnd

Function .onInit
  SetShellVarContext current
  InitPluginsDir
  File /oname=$PLUGINSDIR\sawt-setup.exe "${PAYLOAD_DIR}/sawt.exe"
  StrCpy $HasFailure "0"
  StrCpy $UsbResult "not_requested"
  StrCpy $UsbErr ""
  StrCpy $UsbDetail ""
  StrCpy $VbResult "not_requested"
  StrCpy $VbErr ""
  StrCpy $VbDetail ""
  StrCpy $WantUsb "0"
  StrCpy $WantVb "0"
  Call RunSetupCheck
FunctionEnd

; ---------------------------------------------------------------------------
; Requirements page
; ---------------------------------------------------------------------------

Function RequirementsPageCreate
  !insertmacro MUI_HEADER_TEXT "متطلبات التشغيل" "اختر ما تريد تنزيله من المصادر الرسمية"
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}

  ${NSD_CreateLabel} 0 0 100% 11u "هذه المتطلبات اختيارية لتشغيل صوت+؛ يمكنك إلغاء أي منها والمتابعة."
  Pop $0

  ${NSD_CreateCheckbox} 0 14u 72% 11u "تنزيل أدوات USB (Platform-Tools من Google)"
  Pop $UsbCheck
  ${If} $UsbPresent == "present"
    ${NSD_Check} $UsbCheck
    System::Call 'user32::EnableWindow(p $UsbCheck, i 0)'
    ${NSD_CreateLabel} 73% 14u 27% 11u "موجود"
    Pop $0
  ${Else}
    ${NSD_Check} $UsbCheck
    ${NSD_CreateLabel} 73% 14u 27% 11u "غائب"
    Pop $0
  ${EndIf}
  ${NSD_CreateLabel} 0 26u 100% 20u "التنزيل يتصل بخوادم Google ويكشف عنوان IP لجهازك.$\r$\nتصحيح USB يمنح صلاحيات واسعة لهاتفك."
  Pop $0

  ${NSD_CreateCheckbox} 0 49u 72% 11u "تنزيل VB-CABLE من VB-Audio"
  Pop $VbCheck
  ${If} $VbPresent == "present"
    ${NSD_Check} $VbCheck
    System::Call 'user32::EnableWindow(p $VbCheck, i 0)'
    ${NSD_CreateLabel} 73% 49u 27% 11u "موجود"
    Pop $0
  ${Else}
    ${NSD_Check} $VbCheck
    ${NSD_CreateLabel} 73% 49u 27% 11u "غائب"
    Pop $0
  ${EndIf}
  ${NSD_CreateLabel} 0 61u 100% 32u "التنزيل يتصل بخوادم VB-Audio ويكشف عنوان IP لجهازك؛ VB-CABLE منتج من VB-Audio وتبرعاته مرحب بها عبر shop.vb-audio.com؛ Sawt+ غير تابع لـVB-Audio."
  Pop $0

  ${NSD_CreateLink} 0 96u 55% 11u "اتفاقية Android SDK (تفتح عند الضغط فقط)"
  Pop $TermsLink
  ${NSD_OnClick} $TermsLink OnTermsLinkClick
  ${NSD_CreateCheckbox} 57% 96u 43% 11u "أوافق على اتفاقية Android SDK"
  Pop $TermsCheck

  ${NSD_CreateLabel} 0 112u 100% 24u "لا يفتح صوت+ أي متصفح تلقائيًا. إن فشل التنزيل ستظهر صفحة فيها روابط يدوية رسمية وزر إعادة المحاولة."
  Pop $0
  ${NSD_CreateLabel} 0 134u 100% 16u ""
  Pop $ProgressLabel

  nsDialogs::Show
FunctionEnd

Function OnTermsLinkClick
  Pop $0
  ExecShell "open" "${ANDROID_TERMS_URL}"
FunctionEnd

Function RequirementsPageLeave
  ${NSD_GetState} $UsbCheck $0
  ${NSD_GetState} $VbCheck $1
  ${NSD_GetState} $TermsCheck $2
  StrCpy $WantUsb "0"
  StrCpy $WantVb "0"
  ${If} $UsbPresent != "present"
  ${AndIf} $0 == ${BST_CHECKED}
    ${If} $2 != ${BST_CHECKED}
      MessageBox MB_OK|MB_ICONEXCLAMATION "يجب الموافقة على اتفاقية Android SDK قبل تنزيل أدوات USB (Platform-Tools)."
      Abort
    ${EndIf}
    StrCpy $WantUsb "1"
  ${EndIf}
  ${If} $VbPresent != "present"
  ${AndIf} $1 == ${BST_CHECKED}
    StrCpy $WantVb "1"
  ${EndIf}

  ${If} $WantUsb == "1"
  ${OrIf} $WantVb == "1"
    ${NSD_SetText} $ProgressLabel "جارٍ تجهيز المتطلبات وتنزيلها إن لزم الأمر..."
    System::Call 'user32::UpdateWindow(p $HWNDPARENT)'
    Call RunSetupApply
  ${Else}
    StrCpy $UsbResult "not_requested"
    StrCpy $UsbErr ""
    StrCpy $UsbDetail ""
    StrCpy $VbResult "not_requested"
    StrCpy $VbErr ""
    StrCpy $VbDetail ""
  ${EndIf}

  ${If} $UsbResult == "failed"
  ${OrIf} $VbResult == "failed"
    StrCpy $HasFailure "1"
    ${NSD_SetText} $ProgressLabel "فشل تجهيز بعض المتطلبات؛ ستظهر التفاصيل في الصفحة التالية."
  ${Else}
    StrCpy $HasFailure "0"
    ${NSD_SetText} $ProgressLabel "تم تجهيز المتطلبات."
  ${EndIf}
FunctionEnd

; ---------------------------------------------------------------------------
; Failure page (conditional; skipped when nothing failed)
; ---------------------------------------------------------------------------

Function FailurePageCreate
  ${If} $HasFailure != "1"
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "فشل التثبيت" "فشل تجهيز بعض المتطلبات الاختيارية"
  Call BuildFailureReason
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}

  ${NSD_CreateLabel} 0 0 100% 12u "فشل التثبيت"
  Pop $0
  ${NSD_CreateLabel} 0 14u 100% 58u "$FailureReason"
  Pop $FailureReasonLabel
  ${NSD_CreateLabel} 0 74u 100% 40u "اضغط «التثبيت اليدوي» لفتح الصفحة الرسمية فقط عند الضغط، أو «فحص وإكمال» لإعادة المحاولة للمتطلبات الناقصة، أو تابع تثبيت صوت+ دون المتطلبات."
  Pop $FailureStepsLabel

  ${NSD_CreateButton} 0 112u 30% 14u "التثبيت اليدوي"
  Pop $ManualBtn
  ${NSD_OnClick} $ManualBtn OnManualClick
  ${NSD_CreateButton} 32% 112u 30% 14u "فحص وإكمال"
  Pop $RetryBtn
  ${NSD_OnClick} $RetryBtn OnRetryClick
  ${NSD_CreateButton} 64% 112u 36% 14u "متابعة التثبيت"
  Pop $ContinueBtn
  ${NSD_OnClick} $ContinueBtn OnContinueClick

  ${NSD_CreateLabel} 0 130u 100% 14u ""
  Pop $RetryStatusLabel

  nsDialogs::Show
FunctionEnd

Function OnManualClick
  Pop $0
  StrCpy $1 ""
  ${If} $UsbResult == "failed"
    ExecShell "open" "${PLATFORM_TOOLS_URL}"
    StrCpy $1 "أدوات USB يدويًا: افتح صفحة Platform-Tools الرسمية، نزّل حزمة Windows، فك ضغطها، ثم انسخ adb.exe وAdbWinApi.dll وAdbWinUsbApi.dll إلى مجلد تثبيت صوت+، وبعدها اضغط «فحص وإكمال»."
  ${EndIf}
  ${If} $VbResult == "failed"
    ExecShell "open" "${VBCABLE_URL}"
    ${If} $1 != ""
      StrCpy $1 "$1$\r$\n"
    ${EndIf}
    StrCpy $1 "$1 VB-CABLE يدويًا: افتح صفحة VB-Audio الرسمية، نزّل VB-CABLE لنظام Windows، شغّل المثبّت بصلاحيات المسؤول، وأعد تشغيل ويندوز إن طُلب منك ذلك."
  ${EndIf}
  ${If} $1 != ""
    ${NSD_SetText} $FailureStepsLabel "$1"
  ${EndIf}
FunctionEnd

Function OnRetryClick
  Pop $0
  ${NSD_SetText} $RetryStatusLabel "جارٍ إعادة الفحص والمحاولة..."
  System::Call 'user32::UpdateWindow(p $HWNDPARENT)'
  Call RunSetupCheck
  StrCpy $RetryUsb "0"
  StrCpy $RetryVb "0"
  ${If} $UsbResult == "failed"
    ${If} $UsbPresent == "present"
      StrCpy $UsbResult "ok"
      StrCpy $UsbErr ""
      StrCpy $UsbDetail "already present"
    ${Else}
      StrCpy $RetryUsb "1"
    ${EndIf}
  ${EndIf}
  ${If} $VbResult == "failed"
    ${If} $VbPresent == "present"
      StrCpy $VbResult "ok"
      StrCpy $VbErr ""
      StrCpy $VbDetail "already present"
    ${Else}
      StrCpy $RetryVb "1"
    ${EndIf}
  ${EndIf}
  ${If} $RetryUsb == "1"
  ${OrIf} $RetryVb == "1"
    StrCpy $WantUsb $RetryUsb
    StrCpy $WantVb $RetryVb
    Call RunSetupApply
  ${EndIf}
  ${If} $UsbResult == "failed"
  ${OrIf} $VbResult == "failed"
    StrCpy $HasFailure "1"
    Call BuildFailureReason
    ${NSD_SetText} $FailureReasonLabel "$FailureReason"
    ${NSD_SetText} $RetryStatusLabel "ما زالت بعض المتطلبات تحتاج إصلاحًا؛ راجع السبب أعلاه."
  ${Else}
    StrCpy $HasFailure "0"
    ${NSD_SetText} $FailureReasonLabel "تم إصلاح المتطلبات."
    ${NSD_SetText} $RetryStatusLabel "اضغط «التالي» أو «متابعة التثبيت» للمتابعة."
  ${EndIf}
FunctionEnd

Function OnContinueClick
  Pop $0
  ; Same as the wizard Next button (IDOK = 1).
  SendMessage $HWNDPARENT 0x0111 1 0
FunctionEnd

Function FailurePageLeave
  ; Never block Sawt+ installation because an optional requirement failed.
FunctionEnd

; ---------------------------------------------------------------------------
; Install
; ---------------------------------------------------------------------------

Section "تثبيت صوت+"
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File "${PAYLOAD_DIR}/sawt.exe"
  File "${PAYLOAD_DIR}/sawt-launch.exe"
  File "${PAYLOAD_DIR}/sawt-plus.ico"
  File "${PAYLOAD_DIR}/README-install-ar.txt"
  File "${PAYLOAD_DIR}/README-install-en.txt"
  File "${PAYLOAD_DIR}/LICENSE"
  File "${PAYLOAD_DIR}/THIRD_PARTY_NOTICES.md"
  SetOutPath "$INSTDIR\LICENSES"
  File "${PAYLOAD_DIR}/LICENSES/mbedTLS-LICENSE"
  SetOutPath "$INSTDIR"

  CreateShortCut "$SMPROGRAMS\Sawt+ (صوت+).lnk" "$INSTDIR\sawt-launch.exe" "" "$INSTDIR\sawt-plus.ico" 0
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "Sawt+"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\sawt-plus.ico"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
SectionEnd

; ---------------------------------------------------------------------------
; Uninstall
; ---------------------------------------------------------------------------

Section "Uninstall"
  nsExec::ExecToLog '"$INSTDIR\sawt.exe" shutdown'
  Pop $0

  ; Autostart is opt-in only; remove the Run value in case the user enabled it.
  DeleteRegValue HKCU "${RUN_KEY}" "${RUN_VALUE}"
  Delete "$SMPROGRAMS\Sawt+ (صوت+).lnk"

  MessageBox MB_YESNO|MB_ICONQUESTION "هل تريد الاحتفاظ بالإعدادات والاقترانات؟ نعم = احتفظ بها، لا = احذفها" /SD IDYES IDYES keep_settings IDNO delete_settings
  keep_settings:
    Goto after_settings
  delete_settings:
    RMDir /r "$LOCALAPPDATA\sawt-plus"
  after_settings:

  Delete "$INSTDIR\sawt.exe"
  Delete "$INSTDIR\sawt-launch.exe"
  Delete "$INSTDIR\sawt-plus.ico"
  Delete "$INSTDIR\README-install-ar.txt"
  Delete "$INSTDIR\README-install-en.txt"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD_PARTY_NOTICES.md"
  Delete "$INSTDIR\LICENSES\mbedTLS-LICENSE"
  RMDir "$INSTDIR\LICENSES"
  ; Downloaded Platform-Tools files and helper temp/backup files live in the
  ; per-user app dir; remove them too so the directory is really cleaned.
  Delete "$INSTDIR\adb.exe"
  Delete "$INSTDIR\AdbWinApi.dll"
  Delete "$INSTDIR\AdbWinUsbApi.dll"
  Delete "$INSTDIR\*.sawt-tmp-*"
  Delete "$INSTDIR\*.sawt-bak-*"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
SectionEnd
