# Inventário do Inbox atual (base do nativo)

Levantado em 02/01/2027 no HEAD 3241abc, só leitura. "ponte" = `window.desktop` (`rust/inbox-desktop/src/bridge.js`); rotas sem o prefixo `/api`; `…/x` = `chats/:jid/x`; SSE = `/api/events`. As áreas marcadas com (*) vieram do índice de componentes e das rotas, sem leitura por dentro: conferir antes de virarem cenário.

## O que a pessoa faz hoje
| Área | Funções | Onde | Depende de |
|---|---|---|---|
| Conexão | parear por QR ou código, "Ver conversas salvas", indicador e ajuda, aviso offline com retomada | `ui/main.tsx:361-480`, `4066` | `state`, `pair-code`, `reconnect`, SSE |
| Trilho de contas | trocar, adicionar, renomear, remover, `Ctrl+1..9`, selo | `rust/inbox-desktop/web/rail.js:24,49`; `src/main.rs:225,1643` | só desktop |
| Lista | foto, horário, prévia ou "Rascunho:", não lidas, prioridade, fixada, silenciada, lembrete, adiada, IA e anexos pendentes, espiada no hover, "Mostrar mais", redimensionar, esqueleto e vazios | `ui/main.tsx:509-1162`; `ui/resize.tsx:91` | `chats`, SSE |
| Menu da conversa | fixar, arquivar, trancar, lida/não lida, silenciar, adiar, transcrever, traduzir, idioma, "Desfazer"; teclado completo | `ui/organize.tsx:100-334`; `main.tsx:4186` | `PATCH …` |
| Filtros e etiquetas | abas de status com contagem, arquivadas, trancadas, só não lidas, etiqueta, ordem recente ou "Responder primeiro", barra de classificação | `ui/main.tsx:678-1251` | `labels`, `…/classify` |
| Busca | nome, telefone, prévia, nota, mensagens com trecho marcado, "Conversar com +número", `Ctrl+K`; na conversa `Ctrl+F` | `ui/main.tsx:3001-3089`; `organize.tsx:347` | `search`, `…/search`, `…/messages?around` |
| Conversa | páginas anteriores, "buscar no celular", separadores de dia, agrupamento, divisor de não lidas, ir ao fim, lida só com a janela atendida, presença e digitando, temporárias | `ui/main.tsx:1357-1604`, `1943-2331` | `…/messages`, `history`, `read`, `watch`, `typing`, SSE |
| Tipos de mensagem | texto formatado, foto, vídeo, áudio, documento, figurinha, álbum, contato, enquete, localização, evento, convite, chamada, sistema, fixadas, prévia de link, apagada, visualização única | `ui/rich.tsx:19-217`; `ui/media.tsx:985,1047` | `…/vote`, `accept-invite`, `link-preview`, `media/:chat/:id` |
| Ações na mensagem | reagir, citar, ir à citada, responder no privado, editar, apagar, encaminhar, copiar, favoritar, fixar, info, seleção múltipla | `ui/main.tsx:2734-2952`, `3387`; `message-menu.tsx:56` | `…/react`, `edit`, `delete`, `forward`, `star`, `pin` |
| Envio otimista | estados de envio, prazo de 95 s, reenviar, descartar, marcas de entrega | `ui/main.tsx:2364-2522` | `…/send` com `id`, SSE |
| Campo de texto | Enter envia, formatação por atalho, `@`, `/` respostas rápidas, `:` emoji, Tab traduz, rascunho por conversa, menu "+" | `ui/main.tsx:3481-3759`; `organize.tsx:429-486` | `…/send`, `quick-replies`, `translate`; rascunho no `localStorage` |
| Áudio: ouvir | tocar/pausar (um por vez), posição, forma de onda, 1/1,5/2x, resumo e transcrição | `ui/media.tsx:34-132`, `821-880` | `<audio>` do WebView, `media` com Range, SSE |
| Áudio: gravar | medidor, "Sem som", pausar, prévia, descartar, trocar microfone, transcrever em texto, mínimo 0,5 s | `ui/media.tsx:1213-1586`; `ui/ogg.ts`; `waveform.ts:27` | `getUserMedia`, `MediaRecorder`, `…/send-media` |
| Anexos: enviar | escolher, arrastar, colar, até 10 arquivos e 100 MB, bandeja por conversa, legenda, álbum, visualização única | `ui/main.tsx:1758-1827`, `3152`, `3619`, `4112`; `media.tsx:1147` | `…/send-media`, `…/album` |
| Editor, câmera, figurinhas | editar imagem, tirar foto, escolher figurinha | `ui/image-editor/ImageEditor.tsx:119`; `camera.tsx:47`; `dialogs.tsx:348` | canvas, `getUserMedia`, `stickers` |
| Visualizador | lightbox, zoom, PDF/texto/documento, baixar, abrir no app padrão, copiar, painel Mídia/Documentos/Links | `ui/media.tsx:139-813`; `zoomable-image.tsx:95`; `chat-media.tsx:47` | `media?download`, ponte |
| Grupos (*) | criar, dados, participantes, admin, convite, configurações, foto, sair | `ui/dialogs.tsx:397-689`; `profile.tsx:65`; `group-admin.tsx` | `groups`, `…/participants` etc. |
| Contatos e perfil (*) | nova conversa, salvar/excluir contato, bloquear, exportar, favoritas | `ui/contacts.tsx`; `profile.tsx:65` | `contacts`, `profile`, `…/block`, `…/export` |
| Chamadas e vídeo (*) | ligar, atender, controles, faixa flutuante, histórico, janela sempre no topo | `ui/call.tsx:461`; `src/float.rs:146` | `calls*`, SSE, WebSocket |
| Notificações | toast com Responder e Marcar como lida, Atender/Recusar, som, silêncio programado, selo | `src/main.rs:1120`; `src/toast.rs:225`; `ui/main.tsx:180-338` | Rust + ponte |
| Lembretes e notas (*) | notas, lembretes, concluir | `ui/notes.tsx`; `main.tsx:4004` | `…/reminders`, SSE |
| IA (*) | sugerir resposta, rascunho pendente, resumo, persona, classificar, voucher, tradução, uso, MCP | `ui/main.tsx:1862`, `2525`; `ai-options.tsx` | `ai*`, `mcp/*`, SSE |
| Configurações (*) | geral, IA e conta; tema; backup; sair/redefinir | `ui/settings.tsx:83-700`; `theme.ts` | `settings`, `backup`, `logout`, `reset` |
| Trancas | senha do app, bloqueio por inatividade, pasta e conversa trancadas | `ui/lock.tsx:94`; `locked.tsx`; `main.tsx:3788-3890` | `lock*`, `locked*` |
| Atualização, bandeja, janela | verificar/instalar versão, fechar mantém na bandeja, instância única, posição salva | `ui/update.tsx`; `src/main.rs:1419`, `1863-1937`, `2089` | Rust + ponte |
| Links | externos no navegador; `whatsapp://` abre a conversa com rascunho | `src/main.rs:1708,1401`; `ui/main.tsx:4298` | ponte |
| Atalhos e acessibilidade | `Alt+↑/↓`, `Ctrl+E`, `Ctrl+Enter`, `?`, foco, ARIA | `ui/main.tsx:4249-4296`; `organize.tsx:387` | DOM |

## Primeira fatia (ler, responder texto, áudio, anexos)
Já em Rust, chamável sem HTTP (fato):
- Leitura: `rust/inbox-core/src/store.rs` `list_chats` (407), `get_chat` (485), `list_messages` (492), `list_messages_around` (511), `search` (551); `store_write.rs` `mark_read` (318), `list_media` (666).
- Ações: `rust/inbox-server/src/actions.rs` `send_text` (111), `send_media` (78), `send_album` (94), `read_media` (73), `mark_read` (217).
- Nota de voz: `rust/inbox-wa/src/outgoing.rs:96,172` recebe Ogg/Opus e forma de onda prontos.
- `rust/inbox-audio`: captura e reprodução com cpal, hoje só para chamadas.
- Área de transferência, arquivos e toast estão dentro do binário Tauri: precisam ser extraídos.

Só em TypeScript ou no WebView (fato): captura de voz com medidor e pausa, conversão WebM para Ogg, forma de onda, tocar áudio e vídeo, arrastar e colar, miniatura e dimensões da imagem, envio otimista, rascunhos, formatação no campo.

Inferência: o nativo precisa de Opus com contêiner Ogg (o crate `opus` já está no `rust/Cargo.lock` por dependência, sem uso direto); vídeo dentro do app não tem solução pronta, na 1ª fatia abre no player do sistema.

## Como a interface fala com o domínio
- Hoje: HTTP em `127.0.0.1` com token, mais SSE (`rust/inbox-server/src/http.rs:73-110`).
- O servidor já roda dentro do processo: `inbox_server::start(Config)` devolve `Running { port, token, state, events() }` (`lib.rs:97-232`); `AppState` tem `store`, `wa`, `ai`, `events` públicos (`app.rs:29-58`); `trait WaClient` em `rust/inbox-core/src/wa.rs:403`, com `DisabledWa` para teste.
- Inferência: o nativo chama `actions::*` e `state.store.*` direto. Falta: eventos tipados (hoje saem como texto SSE), regras que moram em `routes.rs` (a partir da 669: "digitando", sincronização do `PATCH`, validação) e o guard de conversa trancada (`routes.rs:238-246`).

## Dois apps na mesma pasta de dados
- Fato: nem o banco (`store.rs:198-240`, WAL) nem a sessão (`rust/inbox-wa/src/client.rs:431-464`) têm trava; a 2ª conexão da mesma sessão derruba a outra (`StreamReplaced`, `client.rs:817-820`); a instância única é plugin do Tauri e não reconhece outro binário.
- Inferência, não testada: dois apps escrevendo disputam a conexão e o estado criptográfico, com risco de perder a sessão; lembretes e IA automática rodariam em dobro. Seguro: só leitura, ou um único dono com trava de arquivo por pasta adotada pelos dois apps.
- Rascunhos e preferências do `localStorage` não são herdados pelo nativo.
