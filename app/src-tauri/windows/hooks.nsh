; MaxGuard was called Pol before version 1.2.0. Both use the same data folder
; (the bundle id is unchanged), so the user's servers and settings carry over.
; Remove the old app quietly first: its uninstaller keeps app data unless
; /DELETEAPPDATA is given, and it drops the old "Pol" autostart entry.
!macro NSIS_HOOK_PREINSTALL
  IfFileExists "$LOCALAPPDATA\Pol\uninstall.exe" 0 maxguard_no_pol
    ; Keep "start with Windows" if it was on for the old app.
    ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Pol"
    StrCmp $0 "" +2 0
      WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "MaxGuard" '"$INSTDIR\MaxGuard.exe" --minimized'
    nsExec::Exec 'taskkill /f /im Pol.exe'
    Pop $0
    Sleep 1500
    ExecWait '"$LOCALAPPDATA\Pol\uninstall.exe" /S _?=$LOCALAPPDATA\Pol'
    RMDir /r "$LOCALAPPDATA\Pol"
  maxguard_no_pol:
!macroend
