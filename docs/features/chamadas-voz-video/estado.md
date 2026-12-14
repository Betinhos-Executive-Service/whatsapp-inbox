# Chamadas de voz e vídeo (portadas do Zeus)

- Nível: 2 (integração nova de protocolo, áudio e câmera; não cabe numa sessão)
- Etapa: 3 de 7 Spec e plano
- Próximo passo: spec.md e plano em fatias (API voip da whatsapp-rust, rust/inbox-wa, faixa no topo em React) · sozinho
- Branch e PR: t3/chamadas-voz-video (de origin/t3/transicao-tauri-main) · ainda não
- Protótipo: C Faixa no topo, em `docs/features/chamadas-voz-video/prototipo/c-faixa-topo.html` (A e B descartadas; ficam no commit 0288e52)
- Go: pendente
- PROD: ainda não
- Atualizado: 14/12/2026 11:04

## Decisões
| Data | Decisão | Por quê | Quem decidiu |
|---|---|---|---|
| 14/12/2026 | Chamadas só no app Tauri: voip da `whatsapp-rust` no `rust/inbox-wa`, tela de chamada em React | Baileys (app Electron) não faz chamadas; o backend Tauri já usa `whatsapp-rust`, cujo 0.8.0 no crates.io tem os recursos `voip*` | Renan (card) |
| 14/12/2026 | Não reescrever a UI em Rust (GPUI/egui); janela de chamada em egui só se o vídeo no webview travar | Custo de semanas e perda do Design System, sem ganho para as chamadas | Renan (card) |
| 14/12/2026 | 1º corte: receber e fazer chamadas | Atender e ligar de dentro da conversa | Renan (card) |
| 14/12/2026 | Voz primeiro; vídeo e câmera num 2º PR | Menor risco no 1º corte | Renan (card) |
| 14/12/2026 | Só chamadas 1:1; grupo fora de escopo | Clientes e motoristas individuais | Renan (card) |
| 14/12/2026 | Windows e Linux | Equipe no Windows, Renan no Linux; câmera terá código por sistema | Renan (card) |
| 14/12/2026 | Tela de chamada: variação C, faixa no topo (recebida e em curso), botão Ligar no cabeçalho e atalho na lista | Não cobre a conversa e ocupa pouco espaço; vídeo (2º PR) terá desenho próprio | Renan (card) |

## Fatos verificados
- Zeus (MIT) usa `whatsapp-rust` por git rev `3f8915e8` com `voip`, codecs libopus e MLOW, vídeo openh264, AEC do WebRTC e câmera por Video4Linux (só Linux). Código: `src/calls.rs`, `src/call_audio/`, `src/ui/call.rs`, `src/ui/call_pip.rs`, `src/backend/worker/calls.rs`.
- O rev do Zeus tem correções além do 0.8.0 (pacing de vídeo, FEC para iPhone): avaliar no plano.
- Depende da transição Electron → Tauri (`docs/features/transicao-tauri/estado.md`, piloto do PR #160 pendente com o Renan) para chegar aos usuários.

## Tarefas e provas
| # | Tarefa | Depende de | Cenário (ação → resultado) | Prova | Nível | Resultado |
|---|---|---|---|---|---|---|

## Pendências e fora de escopo
- Desenho da chamada de vídeo (2º PR): a faixa no topo não tem tela grande; precisa de protótipo próprio.
- Estilo Zeus da interface: pausado na branch `t3/portar-ui-zeus` (decisão do Renan, 14/12/2026).

## Retro
-
