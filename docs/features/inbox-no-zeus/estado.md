# Inbox no Zeus (fork do Zeus com as funções do WhatsApp Inbox)

- Nível: 2 (projeto novo, várias telas, integração com IA e MCP)
- Etapa: 1 de 7 Alinhar
- Próximo passo: Renan cria o fork `renanrmsantos14/<nome>` a partir de `ItIsNotKeshav/Zeus` e liga o repo à sessão · com você
- Branch e PR: registro provisório em `whatsapp-inbox` (`claude/49071de8-2r7uvq`); vai para o fork quando ele existir · ainda não
- Protótipo: pendente (a decidir na spec: telas de status e busca em egui)
- Go: pendente
- PROD: ainda não
- Atualizado: 14/12/2026 10:06

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 14/12/2026 | Base do fork: Zeus (não o ZapFast direto) | escolha dele; atualizações do ZapFast chegam via Zeus | Renan |
| 14/12/2026 | Repo na conta pessoal (`renanrmsantos14/<nome>`) | escolha dele | Renan |
| 14/12/2026 | WhatsApp Inbox atual segue até a paridade; roda como aparelho conectado separado | não ficar sem atendimento na migração | Renan |
| 14/12/2026 | Plataformas: Windows e Linux | manter o AppImage, como hoje | Renan |
| 14/12/2026 | Itens a levar: 1, 4, 6, 8, 11, 12, 13, 14, 16, 18, 19, 21, 23, 24, 25, 26, 27, 28, 31, 32, 34 (lista na seção abaixo); 11 é o mais importante | escolha dele | Renan |

## Itens escolhidos (numeração da lista enviada em 14/12/2026)
1 status Aberta/Aguardando/Resolvida · 4 rascunho por conversa · 6 respostas rápidas · 8 atalhos · 11 transcrição de áudio (Groq) · 12 MCP leitura · 13 MCP `propor_*` com rascunho pendente · 14 MCP envio com dupla validação · 16 texto/anexos/voz/citar/@/formatação · 18 enquete com quem votou · 19 enviar localização e contato · 21 responder em particular no grupo · 23 eventos, convites, ligações e avisos legíveis · 24 agenda e contatos na conta · 25 administrar grupos · 26 bloquear contato · 27 fixar, arquivar, silenciar, não lida · 28 busca em todo o histórico sem acento · 31 aviso de atualização · 32 reconexão com "Atualizando" · 34 versão no canto, release automático, instalador

## Fatos levantados (14/12/2026, clone raso de `ItIsNotKeshav/zeus`)
- Zeus: Rust + egui (fork próprio do egui), ~269 mil linhas em `src/`, pacote único (sem workspace). `whatsapp-rust` por git (rev fixa, feature `voip`); o Inbox usa `whatsapp-rust` 0.8 do crates.io.
- Arquitetura (AGENTS.md): `src/ui/` emite `Action`s aplicadas em `src/app.rs`; `backend.rs` roda tokio em thread própria com `Command`/`Event`. Por conta: `session.db` (SQLite puro) e `archive.db` (SQLCipher, chave no keyring do SO).
- AGENTS.md do Zeus proíbe automação (bots, API, MCP): os itens 12–14 divergem do upstream para sempre.
- Não há transcrição de áudio no Zeus (`voice.rs`, `voice_input.rs` e `audio.rs` são gravação, microfone e push to talk). O item 11 vem do Inbox (Groq).
- Zeus já tem (a confirmar item a item na spec): 16, parte de 18, 27, bandeja, atualização própria (`updates.rs`), administração de grupos (`group_admin.rs`, `new_group.rs`), bloqueio (`blocking.rs`).

## Tarefas e provas (rascunho de ordem; a spec detalha)
| # | Tarefa | Depende de | Cenário (ação → resultado) | Prova | Nível | Resultado |
|---|---|---|---|---|---|---|
| 0 | Fork, CI verde no Windows e no Linux, ambiente cloud, versão no canto (34) | fork criado | push → CI verde, app abre com `vX · data` | CI + print | — | pendente |
| 1 | Transcrição de áudio (11) com Groq | 0 | áudio recebido → texto abaixo da bolha | teste com áudio fictício + print | — | pendente |
| 2 | API local + MCP leitura (12) | 0 | Claude chama `ler_mensagens` → recebe conversa | teste de contrato | — | pendente |
| 3 | MCP `propor_*` e rascunho pendente (13, 4) | 2 | `propor_resposta` → rascunho no composer | teste + print | — | pendente |
| 4 | MCP envio com dupla validação (14) | 3 | `enviar_mensagem` → prévia e código; `confirmar_acao` envia | teste (sem WhatsApp real) | — | pendente |
| 5 | Status por conversa (1) e busca no histórico (28) | 0 | mensagem nova → Aberta; busca sem acento → abre na mensagem | teste + print | — | pendente |
| 6 | Respostas rápidas (6), atalhos (8), restante dos itens | 0 | um cenário por item | testes + prints | — | pendente |

## Pendências e fora de escopo
- Fora de escopo (não escolhidos): 2 etiquetas, 3 adiar, 5 notas e lembretes, 7 responder primeiro, 9 classificação por IA, 10 rascunho e resumo por IA, 15 voucher, 17, 20, 22, 29, 30, 33 (Zeus já tem ou não foram pedidos).
- Bloqueio: a sessão cloud não cria fork nem repo (acesso ao GitHub limitado aos repos ligados).
- Estimativa grosseira até a paridade: 4–8 semanas.

## Retro
-
