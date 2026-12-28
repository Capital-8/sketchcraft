; "Open with" for SketchUp files (.skp): the setup.exe half (open-with.wxs is the .msi's).
; SketchCraft is offered beside whatever opens .skp files now, and that stays the default. Only the program's own entry
; under Applications is written, naming the type it can open; nothing under .skp itself. (An entry in .skp's
; OpenWithProgids makes Windows ask which app to use at the next double-click, and tauri.conf.json's fileAssociations
; would take the default.) Checked on Windows by tools/release/check-open-with.ps1.

!define OPEN_WITH_KEY "Software\Classes\Applications\${MAINBINARYNAME}.exe"

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr SHCTX "${OPEN_WITH_KEY}" "FriendlyAppName" "SketchCraft"
  WriteRegStr SHCTX "${OPEN_WITH_KEY}\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
  WriteRegStr SHCTX "${OPEN_WITH_KEY}\SupportedTypes" ".skp" ""
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegKey SHCTX "${OPEN_WITH_KEY}"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
