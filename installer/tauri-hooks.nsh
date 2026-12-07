; Hooks do instalador NSIS do Tauri (rust/inbox-desktop/tauri.conf.json → installerHooks).
; Transição do Electron: o electron-updater roda este instalador com "--updated /S --force-run".
; Antes de instalar, encerra o app e tira o Electron (pasta, atalhos, chave de desinstalação e
; início com o Windows). Os dados em %APPDATA%\WhatsApp Inbox ficam: o app Tauri usa a mesma pasta.

!define ELECTRON_DIR "$LOCALAPPDATA\Programs\whatsapp-inbox"

!macro NSIS_HOOK_PREINSTALL
  ; Sem /T: na atualização o instalador é filho do app, e encerrar a árvore o mataria.
  ; O nome do exe é o mesmo nos dois apps, então pega também os servidores MCP do Electron.
  nsExec::Exec `"$SYSDIR\taskkill.exe" /F /IM "WhatsApp Inbox.exe"`
  Pop $0
  ; O Windows solta os arquivos do processo encerrado um pouco depois.
  Sleep 1500
  IfFileExists "${ELECTRON_DIR}\Uninstall WhatsApp Inbox.exe" 0 electron_done
    ; _?= roda o desinstalador no lugar e espera; sem ele, o NSIS copia para o TEMP e volta na hora.
    ExecWait `"${ELECTRON_DIR}\Uninstall WhatsApp Inbox.exe" /S _?=${ELECTRON_DIR}` $0
    RMDir /r "${ELECTRON_DIR}"
    !insertmacro RemoveElectronAutostart
  electron_done:
!macroend

; Início com o Windows do Electron: apaga os valores de Run cujo comando aponta para a pasta dele,
; qualquer que seja o nome do valor, e o espelho em StartupApproved\Run.
!macro RemoveElectronAutostart
  Push $R0
  Push $R1
  Push $R2
  Push $R3
  Push $R4
  Push $R5
  StrLen $R4 "${ELECTRON_DIR}"
  StrCpy $R0 0
  run_next:
    EnumRegValue $R1 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" $R0
    StrCmp $R1 "" run_done
    ReadRegStr $R2 HKCU "Software\Microsoft\Windows\CurrentVersion\Run" $R1
    StrCpy $R3 0
    run_scan:
      StrCpy $R5 $R2 $R4 $R3
      StrCmp $R5 "" run_keep
      StrCmp $R5 "${ELECTRON_DIR}" run_delete
      IntOp $R3 $R3 + 1
      Goto run_scan
    run_delete:
      DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" $R1
      DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" $R1
      ; Apagar desloca os índices: o mesmo $R0 já aponta para o próximo valor.
      Goto run_next
    run_keep:
      IntOp $R0 $R0 + 1
      Goto run_next
  run_done:
  Pop $R5
  Pop $R4
  Pop $R3
  Pop $R2
  Pop $R1
  Pop $R0
!macroend

; O electron-updater pede para reabrir com --force-run; o Tauri só reabre com /R.
; Com os dois (atualização vinda do próprio app Tauri), quem reabre é o Tauri.
!macro NSIS_HOOK_POSTINSTALL
  Push $R0
  Push $R1
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "--force-run" $R1
  IfErrors force_run_done
  ClearErrors
  ${GetOptions} $R0 "/R" $R1
  IfErrors 0 force_run_done
    Exec `"$INSTDIR\${MAINBINARYNAME}.exe"`
  force_run_done:
  ClearErrors
  Pop $R1
  Pop $R0
!macroend
