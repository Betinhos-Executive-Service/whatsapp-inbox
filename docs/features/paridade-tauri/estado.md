# Paridade do app Tauri com o Electron

- Nível: 2 (vários comportamentos no desktop, servidor Rust e WhatsApp; remove uma função)
- Etapa: 5 de 7 Construir
- Próximo passo: abrir o PR e fazer o CI passar (compilação, testes Rust, provas no Windows) · sozinho
- Branch e PR: t3/paridade-tauri (de origin/main) · ainda não
- Protótipo: sem protótipo
- Go: 08/12/2026 por Renan (card)
- PROD: ainda não
- Atualizado: 08/12/2026 10:56

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 08/12/2026 | Corrigir altas e médias 1–9 da auditoria num PR separado do #178 | escolha no card | Renan |
| 08/12/2026 | Microfone e câmera liberados sem perguntar só para as páginas locais do app | igual ao Electron; porta aleatória faria o aviso voltar | Renan |
| 08/12/2026 | Downloads perguntam onde salvar | igual ao Electron | Renan |
| 08/12/2026 | Tirar por completo o botão Claude da conversa; MCP fica | card | Renan |
| 08/12/2026 | Assumi: MCP com comando inexistente é registrado de novo sozinho ao abrir | a pergunta virou a remoção do botão; é a opção recomendada | Renan Code |

## Tarefas e provas
| # | Tarefa | Depende de | Cenário (ação → resultado) | Prova | Nível | Resultado |
|---|---|---|---|---|---|---|
| T1 | Desktop: silenciadas, arrastar arquivo, permissões, downloads "Salvar como", wake ao voltar da suspensão (`rust/inbox-desktop`) — Opus | — | 1, 2, 4, 8, 9c | teste Rust do filtro; CI Windows: getUserMedia não dá NotAllowedError, download abre janela "Salvar como", drop chega à página | 4 | construída (a7682ee..f2eb3a9, 50fa624); aguarda CI |
| T2 | Toast: foto, Responder, substituir e sumir ao ler (`toast.rs`, `main.rs`) — Opus | T1 | 5a, 5b | CI Windows: toast criado com tag/grupo (histórico de notificações); QA do Renan para responder | 4 | construída (8cb2cf8); aguarda CI |
| T3 | Preferências de aparência e cópia de configurações na conta nova (`inbox-server` prefs/schemas, `main.rs` add account) — Sonnet | — | 3, 6 | teste Rust e contrato de API; teste da cópia | 4 | construída (4a843d6, 7b15d6f); aguarda CI |
| T4 | MCP: registro quebrado e AppImage (`inbox-server/src/mcp.rs`, `main.rs`) — Sonnet | — | 7a, 7b | teste Rust de `is_registered` com comando inexistente e de `for_current_exe` com `APPIMAGE` | 4 | construída (a24d47a); aguarda CI |
| T5 | WhatsApp: foto de grupo, ban e conexão recusada (`inbox-wa`) — Opus | — | 9a, 9b | teste Rust dos eventos | 4 | construída (136ed07, dbb0d84); aguarda CI |
| T6 | Remover o botão Claude (UI, Node, Rust, contrato) — Sonnet | — | 10 | `pnpm typecheck`, `pnpm test`, testes Rust no CI; print das Configurações sem o item | 4 | construída (ed4439a); aguarda CI |

## Ações críticas (só nível 3)
| # | Ação | Alvo real (ambiente, tabela, registros) | Simulação | Backup conferido | Plano de volta | Executada em |
|---|---|---|---|---|---|---|

## Pendências e fora de escopo
- Itens baixos da auditoria (ver spec).
- Não verificável no CI: WhatsApp real (9a, 9b), responder pelo toast de ponta a ponta, suspensão real (9c).
- 9b ficou diferente do Node de propósito: códigos de recusa além de 500/503 aparecem em português com motivo e prazo (o Node mostrava "Connection Failure").
- Toasts de sessões anteriores do app não somem ao ler a conversa (só os desta sessão).
- Volta da suspensão detectada por salto de relógio (até 5 s de atraso), não por WM_POWERBROADCAST.

## Retro
-
