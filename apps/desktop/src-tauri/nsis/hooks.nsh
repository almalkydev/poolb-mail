!macro NSIS_HOOK_PREINSTALL
  ; During seamless background updates (/S /UPDATE /R), poll every 20ms (up to 3s) for
  ; both poolb-desktop.exe and WebView2Loader.dll to unlock right as the old process exits.
  ${If} $UpdateMode = 1
    Push $R8
    Push $R9

    IfFileExists "$INSTDIR\poolb-desktop.exe" 0 _poolb_wait_dll
    StrCpy $R8 0
  _poolb_wait_exe_loop:
    IntCmp $R8 150 _poolb_wait_dll _poolb_wait_exe_try _poolb_wait_dll
  _poolb_wait_exe_try:
    ClearErrors
    FileOpen $R9 "$INSTDIR\poolb-desktop.exe" a
    IfErrors _poolb_wait_exe_retry
    FileClose $R9
    Goto _poolb_wait_dll
  _poolb_wait_exe_retry:
    Sleep 20
    IntOp $R8 $R8 + 1
    Goto _poolb_wait_exe_loop

  _poolb_wait_dll:
    IfFileExists "$INSTDIR\WebView2Loader.dll" 0 _poolb_wait_done
    StrCpy $R8 0
  _poolb_wait_dll_loop:
    IntCmp $R8 100 _poolb_wait_done _poolb_wait_dll_try _poolb_wait_done
  _poolb_wait_dll_try:
    ClearErrors
    FileOpen $R9 "$INSTDIR\WebView2Loader.dll" a
    IfErrors _poolb_wait_dll_retry
    FileClose $R9
    Goto _poolb_wait_done
  _poolb_wait_dll_retry:
    Sleep 20
    IntOp $R8 $R8 + 1
    Goto _poolb_wait_dll_loop

  _poolb_wait_done:
    Pop $R9
    Pop $R8
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Refresh Windows Explorer icon cache on fresh installs only; during silent updates
  ; ($UpdateMode = 1) skipping synchronous SHChangeNotify shaves ~300-800ms off restart time.
  ${If} $UpdateMode <> 1
    System::Call 'shell32.dll::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  System::Call 'shell32.dll::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
