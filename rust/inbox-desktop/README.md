# inbox-desktop (Tauri 2)

Substitui o Electron de `desktop/`. O servidor (`inbox-server` como biblioteca) roda no mesmo processo, um por conta, em `127.0.0.1` com porta livre; a janela mostra o trilho de contas (`web/rail.html`) e a página da conta ativa (multiwebview, feature `unstable` do Tauri). A ponte `window.desktop` (mesmos métodos e eventos de `desktop/preload.ts`) é injetada por `src/bridge.js`; a UI não muda.

## Build

- Binário: `cargo build --release -p inbox-desktop` (em `rust/`). Linux precisa de `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`.
- Instalador NSIS (Windows): `cargo tauri build` em `rust/inbox-desktop` (gera `WhatsApp Inbox_<v>_x64-setup.exe`). A pasta `dist/` da UI entra como recurso; rode `pnpm build:ui` antes.
- A versão vem do `package.json` da raiz (`build.rs`), como hoje.
- Sem janela de console no Windows (`windows_subsystem = "windows"`; todo subprocesso usa `CREATE_NO_WINDOW`).

## O que muda no workflow de release

1. Trocar o passo `electron-builder` por `cargo tauri build` (runner `windows-latest`, com Rust estável e `pnpm build` da UI antes).
2. Renomear o instalador para `WhatsApp-Inbox-Setup-<versão>.exe` (o nome que o app procura).
3. Publicar junto o `latest.yml` (e `latest-linux.yml` + AppImage no Linux) no mesmo formato do electron-builder: `version`, `files[].url`, `files[].sha512` (base64) e `path`. O atualizador (`src/updates.rs`) lê esse arquivo na release mais recente de `Betinhos-Executive-Service/whatsapp-inbox`, baixa o instalador e confere o SHA512. Não há chave de assinatura do Tauri: a integridade vem desse hash, como já era sem assinatura paga.
4. Intervalo de verificação igual ao atual (2 min). O instalador roda com `/S /R --updated --force-run`.

Dados: mesma pasta do Electron (`<config>/WhatsApp Inbox`, `accounts.json` no mesmo formato), então quem atualiza mantém contas e conversas.

## Limitações conhecidas

- O servidor Rust tem todas as rotas e o WhatsApp (`inbox-wa`). O desktop usa `GET /api/media/:jid/:id?download=1` (copiar e abrir mídia), `POST /api/chats/:jid/read` (marcar como lida no toast) e `POST /api/chats/:jid/send` (resposta pelo toast); todas batem com `server/routes.rs`.
- Toast no Windows (WinRT direto, `src/toast.rs`): foto da conversa recortada em círculo, campo "Responder…", Tag = conversa e Group = conta (o novo substitui o anterior) e limpeza da Central de Ações quando a conversa é lida. Toasts de uma sessão anterior do app não são limpos ao ler (o app só sabe dos que mostrou). Resposta, ativação e limpeza não foram vistas num Windows real; o CI só compila.
- Toast no Linux (D-Bus): foto da conversa quadrada (o servidor de notificações decide o recorte), sem resposta no toast; a mensagem seguinte substitui a anterior pelo id.
- Microfone e câmera: liberados sem pergunta só para a página da conta (`http://127.0.0.1:<porta>`); qualquer outra origem é negada. No Linux o WebKitGTK precisa de `enable-media-stream`, ligado na criação da página; gravação de áudio no Linux real não foi testada.
- Volta da suspensão: detectada por salto do relógio (thread que acorda a cada 5 s; salto acima de 35 s), não por `WM_POWERBROADCAST`; as contas reconectam com até 5 s de atraso.
- Download da página: abre "Salvar como" e o app baixa de novo pela URL (só da origem da conta); downloads de outras origens seguem o padrão do WebView.
- Servidor MCP do Claude Code: o próprio executável com o argumento `mcp` (`INBOX_MCP_FILE` aponta para o `mcp.json` da pasta de dados), sem janela nem servidor HTTP. Só verificado no Linux.
- Menus de edição por clique direito ficam com o menu nativo do WebView.

## Janela flutuante do vídeo
`src/float.rs` (janelas `video-*`, `capabilities/video.json`). Linux: no X11 o "sempre por cima" é um pedido ao gerenciador; no Wayland não é suportado (a janela abre e pode ficar atrás), e a posição pedida também é ignorada.

Conhecido, a conferir no Windows:
- Diálogo nativo do próprio Inbox (Anexar, Salvar como) tira o foco da janela principal e faz a flutuante aparecer.
- Encerrar pela flutuante a fecha com o foco nela: o Windows pode então trazer o Inbox para a frente.
- O Alt+Tab mostra a miniatura da flutuante com o vídeo do contato.

## Não verificado (só havia Linux)

Bandeja e selo no Windows, iniciar com o Windows, instalador NSIS, notificações WinRT, instalação da atualização, lista de arquivos na área de transferência (CF_HDROP pela API), escritas no registro, flags do instalador Tauri, e a ponte `window.desktop` a partir da origem remota (permissão de comandos em `http://127.0.0.1:*`) ao vivo.
