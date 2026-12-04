; Substitui a checagem padrão de "app em execução" do electron-builder.
; Além da janela, sessões do Claude Code mantêm o "WhatsApp Inbox.exe" rodando
; como servidor MCP (ELECTRON_RUN_AS_NODE), e a checagem padrão não consegue
; fechá-los. Encerra todos os processos do executável antes de instalar.
; Sem /T: na atualização pelo app o instalador é filho do "WhatsApp Inbox.exe",
; e encerrar a árvore mataria o próprio instalador. /IM já pega todos pelo nome.
!macro customCheckAppRunning
  nsExec::Exec `"$SYSDIR\taskkill.exe" /F /IM "${APP_EXECUTABLE_FILENAME}"`
  Pop $0
  Sleep 1500
!macroend

; Primeira instalação: o mesmo popup animado do app (installer/splash.ps1 + splash.gif) enquanto
; os arquivos são copiados; some quando o app abre (sinal "pronto") ou em 2 minutos.
; Na atualização pelo app (--updated, silenciosa) quem abre o popup é o próprio app, antes de fechar.
; Num processo do powershell.exe, fora do alcance do taskkill acima; ExecShell não espera.
!include LogicLib.nsh
!include FileFunc.nsh

!macro customInit
  Push $R0
  Push $R1
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "--updated" $R1
  ${If} ${Errors}
  ${AndIfNot} ${Silent}
    CreateDirectory "$TEMP\whatsapp-inbox-splash"
    SetOutPath "$TEMP\whatsapp-inbox-splash"
    File "/oname=splash.ps1" "${PROJECT_DIR}\installer\splash.ps1"
    File "/oname=splash.gif" "${PROJECT_DIR}\installer\splash.gif"
    ExecShell "" "powershell.exe" `-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File "$TEMP\whatsapp-inbox-splash\splash.ps1"` SW_HIDE
  ${EndIf}
  ClearErrors
  Pop $R1
  Pop $R0
!macroend
