# Paridade do app Tauri com o Electron

## Objetivo
Devolver o que o app Windows/Linux perdeu na troca Electron → Tauri (07/12/2026), achado na auditoria de 08/12, e tirar o botão Claude da conversa.

## Fora de escopo
- Links `target=_blank` (PR #178).
- Itens de severidade baixa da auditoria: F5/Ctrl+R, menu do botão direito nativo, flash branco no tema escuro, toast de mensagem não ao vivo, bloqueio feito no celular, recado sem data, contato sem LID, duração de áudio comum, avisos de pedido de entrada no grupo, nome verificado, chamada perdida de vídeo.
- Remover o Electron (`desktop/`).
- MCP: continua; só o registro quebrado é consertado.

## Cenários de aceite
| # | Ação → resultado |
|---|---|
| 1 | Mensagem chega numa conversa silenciada (`mutedUntil` no futuro) → sem toast; silêncio vencido → toast |
| 2 | Arrastar arquivo do Explorer para a conversa → anexo aparece para envio (como no Electron) |
| 3 | Trocar estilo, cor, densidade, cantos ou reduzir animações e reabrir o app → a escolha continua |
| 4 | Gravar voz ou abrir a câmera → funciona sem aviso de permissão; site externo nunca recebe a permissão |
| 5a | Toast de mensagem → foto do contato, botão "Responder…" com campo de texto que envia a resposta |
| 5b | Nova mensagem da mesma conversa → substitui o toast anterior; conversa lida → toasts dela somem da Central de Ações |
| 6 | Adicionar conta → copia todas as configurações não ligadas ao número, etiquetas e respostas rápidas (igual ao `exportSettings` do Node) |
| 7a | MCP registrado com comando que não existe mais (pasta do Electron) → o app registra de novo com o exe atual ao abrir; a tela mostra o estado real |
| 7b | AppImage → MCP registrado aponta para o AppImage (`$APPIMAGE`), não para `/tmp/.mount_*` |
| 8 | Baixar mídia ou exportar → abre "Salvar como" |
| 9a | Grupo troca de foto → foto nova aparece e o aviso "X mudou a foto do grupo" entra na conversa |
| 9b | Conta suspensa ou conexão recusada → a tela mostra o erro, como no Node |
| 9c | PC volta da suspensão → o app força a reconexão (`wake`) |
| 10 | Botão Claude da conversa (agendamento) some da UI, do servidor Node e do Rust, junto com a preferência nas Configurações; classificação por IA com provedor Claude (Anthropic) e MCP continuam |

## Dependentes do que muda
- Botão Claude: `ui/claude-agent.tsx`, `ui/main.tsx`, `ui/settings.tsx`, `ui/api.ts`, `ui/app.css`, `server/app.ts`, `server/http.ts`, `server/prefs.ts`, `rust/inbox-server/src/{ai,prefs,schemas,routes}.rs`, `rust/inbox-ai/src/service.rs`, `rust/inbox-ai/tests/servico.rs`, `tests/api-contract.json`.
- Preferências: contrato `tests/api-contract.json` e paridade Node × Rust.

## Irreversível
Nada. Preferência do botão Claude já gravada fica ignorada no banco.
