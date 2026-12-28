; "Open with" for SketchUp files (.skp): the setup.exe half (open-with.wxs is the .msi's).
; SketchCraft is offered beside whatever opens .skp files now, and never made the default: only a name of our own and an
; entry in the type's OpenWithProgids list are written, not the type's default value. (tauri.conf.json's fileAssociations
; would take the default, so .skp isn't there.) Checked on Windows by tools/release/check-open-with.ps1.

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr SHCTX "Software\Classes\SketchCraft.skp" "" "SketchUp model"
  WriteRegStr SHCTX "Software\Classes\SketchCraft.skp\DefaultIcon" "" "$INSTDIR\${MAINBINARYNAME}.exe,0"
  WriteRegStr SHCTX "Software\Classes\SketchCraft.skp\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
  WriteRegStr SHCTX "Software\Classes\.skp\OpenWithProgids" "SketchCraft.skp" ""
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegKey SHCTX "Software\Classes\SketchCraft.skp"
  DeleteRegValue SHCTX "Software\Classes\.skp\OpenWithProgids" "SketchCraft.skp"
  DeleteRegKey /ifempty SHCTX "Software\Classes\.skp\OpenWithProgids"
  DeleteRegKey /ifempty SHCTX "Software\Classes\.skp"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
