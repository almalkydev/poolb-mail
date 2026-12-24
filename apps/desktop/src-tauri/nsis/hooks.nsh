!macro NSIS_HOOK_POSTINSTALL
  ; Notify Windows Explorer & Taskbar to immediately refresh cached app icons
  System::Call 'shell32.dll::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  System::Call 'shell32.dll::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
