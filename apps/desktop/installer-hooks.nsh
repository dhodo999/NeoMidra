; SteaMidra NSIS installer hooks.
;
; When a legacy Python-era SteaMidra install is detected, back up its user and
; game data first, remove the old version, let the new installer lay down the
; latest build, then merge the backed-up data into the new Rust data directory
; without overwriting anything the new app already created.
;
; The backup runs from the pre-page hook in installer.nsi so it happens before
; Tauri's own reinstall page can invoke the old uninstaller.

Var SM_LEGACY_DIR
Var SM_LEGACY_BACKUP

!macro SM_BACKUP_FILE FILE
  IfFileExists "$SM_LEGACY_DIR\${FILE}" 0 +2
    CopyFiles /SILENT "$SM_LEGACY_DIR\${FILE}" "$SM_LEGACY_BACKUP\"
!macroend

!macro SM_BACKUP_DIR DIR
  IfFileExists "$SM_LEGACY_DIR\${DIR}\*.*" 0 sm_skip_${DIR}
    CreateDirectory "$SM_LEGACY_BACKUP\${DIR}"
    nsExec::ExecToLog 'xcopy "$SM_LEGACY_DIR\${DIR}" "$SM_LEGACY_BACKUP\${DIR}" /E /I /H /Y /Q'
    Pop $0
  sm_skip_${DIR}:
!macroend

Function SM_BackupLegacyData
  StrCmp $SM_LEGACY_BACKUP "" 0 sm_backup_done
  SetRegView 64
  ReadRegStr $SM_LEGACY_DIR HKCU "Software\Midrags\SteaMidra" "InstallDir"
  StrCmp $SM_LEGACY_DIR "" 0 sm_legacy_have_dir
  ReadRegStr $SM_LEGACY_DIR HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\SteaMidra" "InstallLocation"
sm_legacy_have_dir:
  StrCmp $SM_LEGACY_DIR "" 0 sm_legacy_dir_ready
  StrCpy $SM_LEGACY_DIR "$LOCALAPPDATA\SteaMidra"
sm_legacy_dir_ready:
  IfFileExists "$SM_LEGACY_DIR\SteaMidra_GUI.exe" 0 sm_backup_done
  StrCpy $SM_LEGACY_BACKUP "$APPDATA\SteaMidra_legacy_backup"
  CreateDirectory "$SM_LEGACY_BACKUP"
  DetailPrint "Backing up previous SteaMidra data..."
  !insertmacro SM_BACKUP_FILE "settings.bin"
  !insertmacro SM_BACKUP_FILE ".sff_encryption_key"
  !insertmacro SM_BACKUP_FILE "recent_files.json"
  !insertmacro SM_BACKUP_FILE "download_queue.json"
  !insertmacro SM_BACKUP_FILE "download_history.json"
  !insertmacro SM_BACKUP_FILE "acf_pending_queue.json"
  !insertmacro SM_BACKUP_FILE "api_cache.json"
  !insertmacro SM_BACKUP_FILE "analytics.json"
  !insertmacro SM_BACKUP_FILE "gdrive_token.json"
  !insertmacro SM_BACKUP_FILE "gdrive_client.json"
  !insertmacro SM_BACKUP_FILE "official_store_items.json"
  !insertmacro SM_BACKUP_FILE "steam_downgrade_versions.json"
  !insertmacro SM_BACKUP_FILE "fallback_depotkeys.json"
  !insertmacro SM_BACKUP_DIR "saved_lua"
  !insertmacro SM_BACKUP_DIR "manifests"
  !insertmacro SM_BACKUP_DIR "provider_cache"
  !insertmacro SM_BACKUP_DIR "store_metadata"
  !insertmacro SM_BACKUP_DIR "fix_game_cache"
  !insertmacro SM_BACKUP_DIR "webui_custom"
  !insertmacro SM_BACKUP_DIR "dlc_unlocker_cache"
  FileOpen $0 "$SM_LEGACY_BACKUP\.migration_ready" w
  FileWrite $0 "$SM_LEGACY_DIR"
  FileClose $0
sm_backup_done:
FunctionEnd

!macro NSIS_HOOK_PREPAGE
  Call SM_BackupLegacyData
!macroend

!macro NSIS_HOOK_PREINSTALL
  StrCmp $SM_LEGACY_BACKUP "" sm_legacy_call_backup
  Goto sm_legacy_maybe_remove
sm_legacy_call_backup:
  Call SM_BackupLegacyData
sm_legacy_maybe_remove:
  StrCmp $SM_LEGACY_BACKUP "" sm_legacy_done
  IfFileExists "$SM_LEGACY_DIR\SteaMidra_GUI.exe" 0 sm_legacy_check_removed
  DetailPrint "Removing previous SteaMidra version..."
  IfFileExists "$SM_LEGACY_DIR\Uninstall.exe" 0 sm_legacy_no_uninstaller
    ExecWait '"$SM_LEGACY_DIR\Uninstall.exe" /S _?=$SM_LEGACY_DIR' $0
  sm_legacy_no_uninstaller:
  sm_legacy_check_removed:
  IfFileExists "$SM_LEGACY_DIR\*.*" 0 sm_legacy_done
    RMDir /r "$SM_LEGACY_DIR"
    DetailPrint "Previous SteaMidra version removed; installing the latest version."
sm_legacy_done:
!macroend

!macro NSIS_HOOK_POSTINSTALL
  StrCmp $SM_LEGACY_BACKUP "" sm_restore_done
  IfFileExists "$SM_LEGACY_BACKUP\.migration_ready" 0 sm_restore_done
  CreateDirectory "$APPDATA\SteaMidra"
  DetailPrint "Restoring previous SteaMidra data..."
  nsExec::ExecToLog 'robocopy "$SM_LEGACY_BACKUP" "$APPDATA\SteaMidra" /E /XN /XO /XC /XF .migration_ready /R:1 /W:1 /NFL /NDL /NJH /NJS /NP'
  Pop $0
sm_restore_done:
!macroend
