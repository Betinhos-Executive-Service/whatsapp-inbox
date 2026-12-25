# Funções do Zeus no Inbox

- Objetivo: o WhatsApp Inbox (app Tauri) ganha do Zeus chamada de vídeo 1:1 com janela flutuante, aba Ligações, push to talk, link de convite e permissões de grupo, conectar por número de telefone, trancar conversa com código e bloqueio do app por senha.
- Pronto quando: cada tema tem PR com CI verde e prints com dado fictício, e o que depende de WhatsApp real passa no teste do Renan no PC, pelo instalador do PR.
- Fora do escopo: chamada em grupo e link de chamada, canais, mensagens interativas, GIF e figurinhas, conversas favoritas, arquivo cifrado, ajustes de privacidade, proxy, macOS, app Electron, ferramentas novas no MCP.
- Nível: 2 (várias telas, protocolo, áudio e vídeo; não cabe numa sessão)
- Etapa: 6 de 7 Revisar e verificar (tarefas 1 a 3); 5 de 7 Construir para as demais
- Próximo passo: CI verde nos PRs de Grupos, conectar por número e bloqueio; depois teste real no PC do Renan · com Claude
- Branch e PR: `claude/focused-gates-9akqjx` (docs e tema 1) · https://github.com/Betinhos-Executive-Service/whatsapp-inbox/pull/205
- Protótipo: aprovado, variação C (painel ao lado da conversa, com Ampliar) em `prototipo/video-variantes.html?variant=C`; demais telas seguem o `DESIGN.md`, sem protótipo
- Go: 25/12/2026 00:18 · Renan (card): tudo, na ordem do plano; um PR por tema em branches `claude/<tema>` saindo da `main`; sem merge sem o ok dele
- PROD: ainda não
- Atualizado: 25/12/2026 00:51

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 25/12/2026 | Contrato confirmado (objetivo, pronto quando, fora do escopo) | — | Renan (card) |
| 25/12/2026 | Chamada em grupo e link de chamada ficam de fora por enquanto | Experimental no próprio Zeus (vídeo trava, o WhatsApp pode recusar por conta); mantém a decisão de 14/12 | Renan (card) |
| 25/12/2026 | Conversa trancada fica fora de tudo: lista, busca, avisos, IA e MCP | Só abre com o código | Renan (card) |
| 25/12/2026 | Ordem: dos temas menores para o maior | Resposta dele foi "tudo" (sem preferência); três entregas curtas antes do vídeo | Claude (assumido) |
| 25/12/2026 | Um PR por tema, cada um saindo da `main`; nenhum merge sem o ok dele (merge publica release) | Regra do projeto e PR pequeno | Claude (assumido) |
| 25/12/2026 | Bloqueio do app como no Zeus: senha de 6+ caracteres, tranca ao abrir, por tempo parado e por atalho; é tranca de tela, o `inbox.db` continua sem cifragem | Paridade com o Zeus; cifrar o banco está fora do escopo | Claude (assumido) |
| 25/12/2026 | Conversa trancada funciona normalmente com a pasta aberta (no Zeus é só leitura) | Menos código e mais útil para atendimento | Claude (assumido) |
| 25/12/2026 | Tela de vídeo: variação C, painel ao lado da conversa, com Ampliar | Dá para digitar e consultar a conversa durante a chamada | Renan (card) |
| 25/12/2026 | Com o app bloqueado, o MCP continua lendo e enviando | O bloqueio esconde só a tela; parar junto derrubaria as automações a cada bloqueio automático. Trancada segue fora do MCP | Renan (card) |
| 25/12/2026 | Vídeo começa por um ensaio técnico de uma sessão (tarefa 12) | Provar no PC dele que os quadros chegam à interface sem travar antes de abrir os PRs de vídeo | Claude (proposto), Renan (Go) |
| 25/12/2026 | Segurança (Grupos): sem superfície tocada | Sem segredo, entrada nova sem autenticação além das rotas locais já existentes, nem dependência nova | Claude |
| 25/12/2026 | Sem troca de biblioteca: `whatsapp-rust` 0.8.0 já tem convite, permissões, pareamento por código e vídeo | Conferido no código da crate | Claude |

## Tarefas e provas
Modelo Sonnet salvo indicação; Opus em segurança (bloqueio, trancadas) e tempo real (vídeo). Cada tarefa de tela carrega `emil-design-eng` antes da primeira edição de UI.

| # | Tarefa | Depende de | Cenários (IDs da spec) | Modelo | Feita |
|---|---|---|---|---|---|
| 1 | PR Grupos: `invite_link` e `set_group_setting` no `WaClient`, rotas, seção no perfil do grupo (tela: emil-design-eng), fake-api e testes | — | G1–G5 | Sonnet |25/12/2026: código, testes e prints no #205; falta grupo real |
| 2 | PR Conectar por número: pedido de código no `inbox-wa`, rota, caminho novo na tela de conexão e em Contas (tela: emil-design-eng), testes | — | P1–P4 | Sonnet | — |
| 3 | PR Bloqueio do app: verificador no servidor, rotas `lock`, tela de bloqueio, bloqueio automático, atalho, aviso sem conteúdo (tela: emil-design-eng) | — | B1–B5 | Opus | — |
| 4 | PR Trancar conversa: `chats.locked`, filtro em toda leitura de `chats`, pasta Trancadas, MCP e IA de fora (tela: emil-design-eng) | 3 | T1–T6 | Opus | — |
| 5 | PR Ligações: aba com histórico e filtro Perdidas (tela: emil-design-eng) | 4 (só L3) | L1–L3 | Sonnet | — |
| 6 | Mesmo PR de Ligações: apertar para falar (preferência, tecla, microfone fechado, indicador na faixa) | — | L4–L5 | Sonnet | — |
| 7 | PR Vídeo 1: oferta e aceite com vídeo no `inbox-wa`, `openh264` para codificar e decodificar, controle de banda e de perda portados do Zeus, registro no chat | 12 | V1, V2, V6, V7 | Opus | — |
| 8 | PR Vídeo 1: câmera por sistema (Windows e Linux), escolha e teste em Configurações | 7 | V4, V8 | Opus | — |
| 9 | PR Vídeo 2: painel de vídeo ao lado da conversa e modo Ampliar (variação C), quadros do servidor para a interface (tela: emil-design-eng) | 7, 8 | V1–V3 | Sonnet | — |
| 10 | PR Vídeo 3: janela flutuante sempre no topo | 9 | V5 | Sonnet | — |
| 12 | Ensaio técnico do vídeo (descartável): quadros do decodificador até a interface web, medido no PC do Renan; decide webview ou janela nativa | 6 | viabilidade de V1 e V6 | Opus | — |
| 11 | Teste real de cada PR no PC do Renan (sessão local, instalador do PR) | cada PR | P2, G1–G3, L4, V1–V8 | Renan | — |

## Ações críticas (só nível 3)
| # | Ação | Alvo real (ambiente, tabela, registros) | Simulação | Backup conferido | Plano de volta | Executada em |
|---|---|---|---|---|---|---|

## Pendências e fora de escopo
- Vídeo é a parte longa (estimativa: várias sessões). No Zeus são cerca de 5 mil linhas de câmera, codec e controle de banda, e no Inbox falta decidir como os quadros chegam à interface web (a decisão de 14/12 já previa janela nativa se o vídeo no webview travar).
- Chamada em grupo e link de chamada: a `whatsapp-rust` 0.8.0 já tem (`group_call_by_id`, `call_link`); fica para um pedido futuro.
- MCP sem ferramentas novas para convite, permissões ou pareamento (não pedido).
- README do Inbox diz que ligação é só no celular: corrigir no PR de Ligações.
- Skill de layout `ui-ux-pro-max` e MCP de referências não existem na VM cloud; referências usadas: tela de chamada do Zeus e a faixa de voz do próprio Inbox.

## Retro
-
