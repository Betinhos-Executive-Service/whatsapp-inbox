# Transição do app desktop: Electron → Tauri

## Objetivo
O release publica o app Tauri (Rust) no lugar do Electron. Quem tem o Electron instalado recebe o Tauri pelo update normal e fica só com o app novo. Contas e conversas ficam, e o WhatsApp pede o QR uma vez.

## Fora de escopo
- Remover `desktop/` e o electron-builder: fica para outro PR, depois de estável.
- Assinatura paga do instalador.
- Mudanças na interface ou no servidor.

## Como funciona
- Release (`release.yml`, job `installer`): troca `pnpm release` (electron-builder) por `pnpm release:tauri`, que:
  1. compila a UI;
  2. roda `tauri build` (Windows: NSIS; Linux: AppImage);
  3. renomeia o instalador para os nomes de hoje (`WhatsApp-Inbox-Setup-<v>.exe` e `WhatsApp-Inbox.AppImage`);
  4. escreve o `latest.yml` e o `latest-linux.yml` no formato do electron-builder (`version`, `files[].url/sha512/size`, `path`, `sha512`, `releaseDate`);
  5. envia tudo pela mesma rotina de envio com conferência.
  - Sem `.blockmap`: o electron-updater baixa o arquivo inteiro.
- Versão do instalador: a do `package.json` (`tauri.conf.json` → `"version": "../../package.json"`).
- Executável: `WhatsApp Inbox.exe` (`mainBinaryName`), o mesmo nome do Electron. Quem encerra o Electron aberto é o hook de pré-instalação (por nome do exe, antes da checagem do Tauri, que confere pelo caminho).
- Hook NSIS do Tauri (`installerHooks`), antes de instalar:
  - encerra `WhatsApp Inbox.exe` (inclusive os processos MCP);
  - se existir `%LOCALAPPDATA%\Programs\whatsapp-inbox`, roda o desinstalador do Electron em silêncio e espera terminar. Assim saem a pasta, os atalhos e a chave de desinstalação, e `%APPDATA%\WhatsApp Inbox` fica;
  - apaga os valores de `HKCU\...\Run` que apontam para essa pasta.
- Hook NSIS do Tauri, depois de instalar: com `--force-run` (o electron-updater o passa), abre o app. É o mesmo efeito do `/R` do Tauri.
- Linux: o electron-updater troca o arquivo do AppImage. A pasta de dados (`~/.config/WhatsApp Inbox`) é a mesma.

## Cenários de aceite
1. Push na `main` → a release tem `WhatsApp-Inbox-Setup-<v>.exe`, `latest.yml`, `WhatsApp-Inbox.AppImage` e `latest-linux.yml`, com o sha512 conferindo.
2. Windows com o Electron v0.0.169 instalado e um marcador em `%APPDATA%\WhatsApp Inbox` → roda o instalador Tauri com `--updated /S --force-run`, como faz o electron-updater. Resultado:
   - a pasta `Programs\whatsapp-inbox` e a chave de desinstalação do Electron somem;
   - o app Tauri fica instalado, os atalhos abrem o exe novo e o marcador continua lá;
   - o processo do app novo está rodando.
3. Instalação nova, sem o Electron → instala e abre normalmente.
4. Atualizar de Tauri para Tauri (`/S /R --updated --force-run`) → reabre sem duplicar.
5. Piloto (Renan): o update real a partir do Electron na máquina dele, depois parear pelo QR.

## Quem depende
- `release.yml` (job `installer`), `scripts/release.mjs finish` (exige `latest.yml`), `pr.yml` (instalador e print do popup), electron-updater nas máquinas (lê `latest.yml`), MCP registrado no Claude Code (passa a apontar para o exe Tauri, que se registra de novo ao abrir).

## Irreversível
- Depois do merge, cada máquina que atualizar perde o Electron, porque o desinstalador roda. Voltar exige publicar um Tauri corrigido, e não o Electron.
- O WhatsApp pede o QR de novo (sessão `wa-rust/`).
