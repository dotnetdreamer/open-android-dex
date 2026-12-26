; What the installer does beside Tauri's own (tauri.conf.json, installerHooks).
;
; The program by the clock (openandroiddex-tray.exe, doc/tray-and-files.md) runs
; on when the app is closed. Windows replaces and removes no file of a program
; that runs, and the installer closes only the app itself. So this one is told
; to end first, and waited for: the phones' folders go from Explorer before it
; does, and the windows of phones' screens, which are programs of their own and
; end with it. A file that was still on its way to a phone stays here, and goes
; the next time that phone's files are opened. One that was dropped on a window
; is not waited for either, and has to be dropped again.

!macro OADX_END_TRAY
  ${If} ${FileExists} "$INSTDIR\resources\bin\openandroiddex-tray.exe"
    DetailPrint "Closing the icon by the clock"
    ExecWait '"$INSTDIR\resources\bin\openandroiddex-tray.exe" --end'
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro OADX_END_TRAY
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro OADX_END_TRAY
!macroend
