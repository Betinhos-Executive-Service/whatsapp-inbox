---
name: verificar-instalador-tauri
description: "Verifica os instaladores do app Tauri e a migração Electron → Tauri (installer/tauri-hooks.nsh, rust/inbox-desktop/tauri.conf.json, scripts/tauri.mjs, scripts/upload-assets.mjs, .github/workflows/tauri.yml e release.yml) no CI: NSIS no Windows com a troca do Electron, AppImage no Linux e os latest*.yml. Use após mudar esses arquivos."
---
# Verificar instalador Tauri

## Cobre
- `installer/tauri-hooks.nsh`, `rust/inbox-desktop/tauri.conf.json`, `scripts/tauri.mjs`, `scripts/upload-assets.mjs`, `scripts/release.mjs`, `.github/workflows/tauri.yml`, `.github/workflows/release.yml`.
- Tempo de abertura: `rust/inbox-desktop/src/opening.rs`, `setup`/`start_instance` em `main.rs` e `scripts/ci/mede-abertura.ps1`.

## Preparar ambiente
- Nada local: o NSIS só roda no Windows. A prova é o workflow `tauri` do PR (runner `windows-latest` e `ubuntu-latest`).
- Local, só o leve: `node --check scripts/tauri.mjs scripts/upload-assets.mjs` e `cargo build --release -p inbox-desktop` em `rust/`, que valida o `tauri.conf.json` (versão por `../../package.json`, `mainBinaryName`).

## Roteiro
1. Push no PR → o workflow `tauri` roda.
2. Job `windows`: `pnpm exe:tauri` gera `release/WhatsApp-Inbox-Setup-<v>.exe` e `latest.yml` (artefato `instalador-tauri-windows`). O job `provas` usa esse instalador em duas máquinas ao mesmo tempo. Dentro de cada parte a ordem importa: um passo usa o app aberto pelo anterior.

   `provas (migracao)`, mais roda do mouse, teclado e microfone:
   - instala o Electron publicado (`ELECTRON_VERSION`), grava um marcador em `%APPDATA%\WhatsApp Inbox` e o valor `Run` do Electron;
   - roda o Tauri com `--updated /S --force-run` e espera: a pasta `Programs\whatsapp-inbox` some, o exe novo fica em `%LOCALAPPDATA%\WhatsApp Inbox`, o marcador continua, o `Run` do Electron some, há 1 desinstalador "WhatsApp Inbox*", todos os atalhos apontam para o exe novo e o app abre;
   - depois, a atualização Tauri → Tauri (`/S /R --updated --force-run`) deixa exatamente 1 processo do app.
   - "Bloqueio do app pelo atalho e pela senha" (entrada real do Windows): define uma senha gerada na hora pela API da página, `Ctrl+Shift+L` com a janela em foco tem de bloquear (a página fica só com a tela de bloqueio e o foco no campo da senha), a senha digitada e Enter desbloqueiam, e o passo termina sem senha mesmo se falhar; guarda `prova/bloqueio.png`;

   `provas (arquivos)`, em máquina limpa (Tauri com `/S`, sem Electron), mais "Salvar como", arrastar arquivo e link no navegador:
   - "Janela reabre na mesma posição e tamanho" move e redimensiona a janela (SetWindowPos), encerra o app à força e exige que ele reabra com o mesmo retângulo (±2 px); mostra o `%APPDATA%\br.com.betinhos.whatsapp-inbox\.window-state.json` do plugin window-state;
   - por fim, o passo "Atualizar pelo botão do app" pede `update:install-version` pela ponte (o mesmo caminho do "Atualizar agora"): o app tem de fechar sem travar, instalar a v0.0.173 e reabrir; e, em toda amostra (0,5 s) com o app fechado, o popup do instalador (`splash.ps1` num powershell) tem de estar vivo. Guarda `prova/durante-atualizacao.png` e o `splash.log` (`abrindo` → `exibindo`; erro do script aparece como `erro: ...`). Se falhar, o passo mostra o fim do `atualizacao.log` e eventos 1000 (travamento) do Windows.
3. Job `abertura`: instala a versão publicada e a do PR, usa o mesmo banco fictício de 93 mil mensagens e mede a frio o tempo até a janela e até a lista de conversas. Falha se a janela passar de 1,3 s ou se as conversas demorarem mais de 25% acima da publicada (a do PR é compilada sem otimização). Baixe `prova-abertura` (tabela `abertura.md`, prints de cada momento e `abertura.log`). Na máquina de quem usa, os tempos de cada etapa ficam em `%APPDATA%\WhatsApp Inbox\logs\abertura.log`.
4. Job `linux`: `pnpm exe:tauri` gera `WhatsApp-Inbox.AppImage`, e o sha512 do `latest-linux.yml` confere.
5. Baixe os artefatos `prova-migracao-windows` (`depois-migracao.png`, `bloqueio.png` e logs) e `prova-arquivos-windows` (`durante-atualizacao.png`, `splash.log` e logs) e mostre o print.

## Casos de borda
- O nome do exe é o mesmo nos dois apps (`WhatsApp Inbox.exe`): o `taskkill` do hook também encerra os servidores MCP do Electron.
- `--force-run` sem `/R` (electron-updater): quem reabre é o hook. Com `/R` (atualizador do Tauri): quem reabre é o Tauri, e o hook não abre um segundo app.
- O feed não tem `.blockmap`: o electron-updater baixa o arquivo inteiro.
- Mudou o `[profile.release]` ou o `rust-cache` do `release.yml`: a 1ª release recompila tudo (~500 linhas `Compiling`) e tem de salvar o cache; a 2ª tem de compilar só os crates `inbox-*`. "full match: true" com centenas de `Compiling` é cache que não serve (v0.0.222).

## Evidência obrigatória
- Link da execução do workflow `tauri`, mais o print `depois-migracao.png` em `.verificacao/<data>-<branch>/`.

## Limites
- O CI simula o electron-updater pelos argumentos. O caminho do botão do Tauri é testado pela ponte, sem clicar no botão; o update real fica com o piloto na máquina do Renan.
- O WhatsApp (QR) fica fora do CI: o job roda com `WA_DISABLED=1`.
