# Paridade do app Tauri com o Electron

- Nível: 2 (vários comportamentos no desktop, servidor Rust e WhatsApp; remove uma função)
- Etapa: 7 de 7 Entregar
- Próximo passo: merge do #180 com CI verde (ok do Renan em 08/12) e QA do Renan no app Windows · Renan
- Branch e PR: t3/paridade-tauri (de origin/main) · #180
- Protótipo: sem protótipo
- Go: 08/12/2026 por Renan (card)
- PROD: ainda não
- Atualizado: 08/12/2026 11:57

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
| T1 | Desktop: silenciadas, arrastar arquivo, permissões, downloads "Salvar como", wake ao voltar da suspensão (`rust/inbox-desktop`) — Opus | — | 1, 2, 4, 8, 9c | teste Rust do filtro; CI Windows: getUserMedia não dá NotAllowedError, download abre janela "Salvar como", drop chega à página | 4 | provada no CI Windows: microfone `ok`, "Salvar como" abriu e Esc não baixou, arquivo arrastado chegou (1); testes Rust ok |
| T2 | Toast: foto, Responder, substituir e sumir ao ler (`toast.rs`, `main.rs`) — Opus | T1 | 5a, 5b | CI Windows: toast criado com tag/grupo (histórico de notificações); QA do Renan para responder | 4 | provada no CI Windows: microfone `ok`, "Salvar como" abriu e Esc não baixou, arquivo arrastado chegou (1); testes Rust ok |
| T3 | Preferências de aparência e cópia de configurações na conta nova (`inbox-server` prefs/schemas, `main.rs` add account) — Sonnet | — | 3, 6 | teste Rust e contrato de API; teste da cópia | 4 | testes Rust de prefs, schema e cópia ok |
| T4 | MCP: registro quebrado e AppImage (`inbox-server/src/mcp.rs`, `main.rs`) — Sonnet | — | 7a, 7b | teste Rust de `is_registered` com comando inexistente e de `for_current_exe` com `APPIMAGE` | 4 | testes Rust ok |
| T5 | WhatsApp: foto de grupo, ban e conexão recusada (`inbox-wa`) — Opus | — | 9a, 9b | teste Rust dos eventos | 4 | testes Rust de eventos e ingest ok |
| T6 | Remover o botão Claude (UI, Node, Rust, contrato) — Sonnet | — | 10 | `pnpm typecheck`, `pnpm test`, testes Rust no CI; print das Configurações sem o item | 4 | typecheck, testes TS e contrato ok |

## Ações críticas (só nível 3)
| # | Ação | Alvo real (ambiente, tabela, registros) | Simulação | Backup conferido | Plano de volta | Executada em |
|---|---|---|---|---|---|---|

## Pendências e fora de escopo
- Itens baixos da auditoria (ver spec).
- Não verificável no CI: WhatsApp real (9a, 9b), responder pelo toast de ponta a ponta, suspensão real (9c).
- 9b ficou diferente do Node de propósito: códigos de recusa além de 500/503 aparecem em português com motivo e prazo (o Node mostrava "Connection Failure").
- Toasts de sessões anteriores do app não somem ao ler a conversa (só os desta sessão).
- Volta da suspensão detectada por salto de relógio (até 5 s de atraso), não por WM_POWERBROADCAST.

## Revisão (Opus, 08/12/2026)
- Aprovar com ajustes; corrigidos: download sem "Salvar como" da 2ª conta no Linux (WebContext compartilhado), arquivo existente apagado em falha (`.part`), diálogo sem janela-pai, aviso de sistema virando toast, conta nova sem broadcast, volta da suspensão por relógio de parede (agora relógios de boot × acordado), XML com caractere de controle, laço de reconexão a cada 30 s na suspensão da conta, registro MCP antigo `--mcp-server` visto como atual.
- Ficou: pasta `avatars/` sem limpeza; corrida estreita toast × leitura; caminho com acento no `src` do toast sem prova no Windows.

## Qualidade (qualidade-antes-do-pr, 08/12/2026)
- Simplificação em 2 passadas (6de771b; 2ª sem mudanças). `/code-review high --fix`: 4 de 7 corrigidos (7c281bd): envio pelo toast com prazo de 120 s, suspensão limpa no vencimento e ao desvincular, foto do toast em `.part`, falha do `copy_settings` no log.
- Ficaram (nits): texto do ban sem contagem regressiva; permissão de mídia pela página, não pelo frame (Tauri não expõe); volta da suspensão do PC reconecta mesmo com ban em curso.
- Prints da interface (sessão cloud, seed fictício): sem botão Claude na conversa e nas Configurações; branch `prova-prints`, `pr180/`.

## Retro
- Funcionou: provas reais no runner Windows (getUserMedia, diálogo "Salvar como", DoDragDrop, servidor local para links) pegaram o que teste unitário não pegaria.
- Falhou: um ajuste da revisão (`local_ports`) quebrou o build (E0716) e só o CI viu, porque não se compila local. Ajuste em Rust que mexe em empréstimo de lock deve ir num commit pequeno, empurrado sozinho, para o CI apontar logo.
- Falhou: o #182 corrigiu em paralelo o mesmo ponto (silenciadas) na main. Mudança já em andamento num PR aberto vale anotar no PR para outras sessões não refazerem.
