!macro NSIS_HOOK_PREINSTALL
  ; During seamless background updates (/S /UPDATE /R), give the gracefully exiting
  ; Poolb Mail process a brief window to release file handles before overwriting.
  ${If} $UpdateMode = 1
    IfFileExists "$INSTDIR\poolb-desktop.exe" 0 _poolb_wait_done
    Push $R8
    Push $R9
    StrCpy $R8 0
  _poolb_wait_loop:
    IntCmp $R8 20 _poolb_wait_cleanup _poolb_wait_try _poolb_wait_cleanup
  _poolb_wait_try:
    ClearErrors
    FileOpen $R9 "$INSTDIR\poolb-desktop.exe" a
    IfErrors _poolb_wait_retry
    FileClose $R9
    Goto _poolb_wait_cleanup
  _poolb_wait_retry:
    Sleep 150
    IntOp $R8 $R8 + 1
    Goto _poolb_wait_loop
  _poolb_wait_cleanup:
    Pop $R9
    Pop $R8
  _poolb_wait_done:
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Notify Windows Explorer & Taskbar to immediately refresh cached app icons
  System::Call 'shell32.dll::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  System::Call 'shell32.dll::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
