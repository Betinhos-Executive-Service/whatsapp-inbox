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
  IfFileExists "${ELECTRON_DIR}\Uninstall WhatsApp Inbox.exe" 0 electron_done
    ; _?= roda o desinstalador no lugar e espera; sem ele, o NSIS copia para o TEMP e volta na hora.
    ExecWait `"${ELECTRON_DIR}\Uninstall WhatsApp Inbox.exe" /S _?=${ELECTRON_DIR}` $0
    RMDir /r "${ELECTRON_DIR}"
    ; Início com o Windows do Electron: o nome do valor é o AppUserModelId dele.
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "br.com.betinhos.whatsapp-inbox"
    DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "br.com.betinhos.whatsapp-inbox"
  electron_done:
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
