# Chamadas de voz e vídeo (portadas do Zeus)

- Nível: 2 (integração nova de protocolo, áudio e câmera; não cabe numa sessão)
- Etapa: 6 de 7 Verificar
- Próximo passo: CI verde do polimento e ok do Renan para o merge · com Renan
- Branch e PR: t3/chamadas-voz-video (main v0.0.207 mesclada em ee0b7e0) · PR #199, base main
- Protótipo: C Faixa no topo, em `docs/features/chamadas-voz-video/prototipo/c-faixa-topo.html` (A e B descartadas; ficam no commit 0288e52)
- Go: 14/12/2026 11:13 por Renan (card)
- PROD: ainda não
- Atualizado: 14/12/2026 13:36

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
| 1 | Ligar a feature `voip` no `rust/inbox-wa` e compilar no CI (Windows MSVC e Linux, cmake do libopus) | — | push → `rust.yml` e `tauri.yml` verdes nos dois sistemas | logs do CI | 4 | não provado |
| 2 | Chamadas no backend sem áudio real: estado da chamada, `WaEvent::Call` → SSE `call`, rotas `call/accept/reject/hangup/mute/device`, flag `calls` no status, recusa automática da 2ª chamada, stub no `WaClient` falso | 1 | testes Rust: oferta → evento `ringing`; accept/reject/hangup mudam o estado; 2ª oferta recusada; registro no chat igual ao de hoje | `cargo test` no CI | 4 | passou (local): 71 testes em inbox-core/wa/server (a8a0861); CI pendente |
| 3 | Áudio nativo (Opus): `cpal` captura e toca, reamostragem para 16 kHz/960, AEC `sonora`, troca de dispositivo sem derrubar, toque e chamando sintetizados | 1 | teste do conversor (48k/2ch, 44.1k/1ch → 960 amostras); exemplo `eco-local` grava e devolve o microfone no Linux do Renan | `cargo test` + execução local | 4 | passou (local): 15 testes, AEC −70 dB em eco sintético (6f6acc4); som real e Windows não provados |
| 4 | Faixa no topo, botão Ligar no cabeçalho e atalho na lista (tela: ui-ux-pro-max, emil-design-eng); cria `DESIGN.md` | 2 | dev server com fake-api emitindo `call` → faixas tocando, chamando e em curso; botões chamam as rotas; Electron/grupo sem botão | prints + `pnpm typecheck`/`pnpm test` | 4 | passou (local): 13 prints com fake-api em `prints/depois-*.png`, 7 testes de `call-state` (7ee5ce0); typecheck e suíte completa no CI |
| 5 | Notificação com Atender e Recusar (Windows e Linux) | 2 | chamada com a janela minimizada → toast com os 2 botões; clicar atende/recusa | print no Linux; Windows pelo instalador do PR | 4 | passou (local): 5 testes do toast (defea46); print do toast e Windows não provados |
| 6 | Ponta a ponta com WhatsApp real (no Linux do Renan, números da equipe) | 2, 3, 4, 5 | cenários 1 a 10 da spec, um por um | gravação/prints e registro no chat | 5 | passou: teste real do Renan no Betinhos-Renan (0.0.208, Windows), 14/12/2026 13:27 |

## Pendências e fora de escopo
- Chamada feita pelo app agora grava no chat como mensagem minha ("Chamada de voz · mm:ss", "não atendida" sem contar como não lida, "recusada"): `Core::dial_call` + 3 testes em `ingest.rs`.
- Recusar grava "chamada perdida" (como o cenário 3); 2ª oferta não emite evento para a faixa.
- Microfone fica no padrão do sistema; o seletor troca só a saída.
- AEC: outro lado falando sem parar pode cortar a voz local (teste de ruído contínuo).
- Atualizar a skill `verificar-rust` com o crate `inbox-audio` (no `verificacao-manter`).
- Toast de chamada no Windows (`scenario="incomingCall"`, XML próprio via crate `windows` após o merge da main) leva Tag = id da chamada e Group = conta e sai pelo `History` quando a chamada acaba (`toast::close_call`; não verificado no Windows real, só compilação no CI); no Linux some pelo reenvio com o mesmo id. Toast ignora o horário de silêncio.
- Build local precisa de `cmake` e `libasound2-dev` (o CI já instala).
- Revisão Opus (14/12/2026): corrigidos 1-6, 8, 10, 12; item 7 (remoção do toast `IncomingCall` no Windows) resolvido no merge da main pelo toast WinRT com Tag/Group; pendentes: corrida do `call_toasts` no desktop e AEC com `try_lock`/alocação na thread de áudio (`inbox-audio/src/lib.rs`).
- Assumido na spec: áudio no Rust com `cpal` + `sonora` (não o `fastframe-audio` do Zeus, que é git sem release e puxa PipeWire); 3 textos prontos no "Mensagem"; UI só mostra Ligar quando o backend anuncia `calls`.
- Modelos: tarefas 1, 2, 4, 5 em Sonnet; 3 em Opus (áudio em tempo real); 6 com o Renan.
- Desenho da chamada de vídeo (2º PR): a faixa no topo não tem tela grande; precisa de protótipo próprio.
- Estilo Zeus da interface: pausado na branch `t3/portar-ui-zeus` (decisão do Renan, 14/12/2026).

- Qualidade (14/12/2026): 3 passadas de simplificação, `vercel-react-best-practices`, `code-review high --fix` (9 de 10 corrigidos). ux-audit Fluxo: Conditional Pass; corrigidos 409 sem faixa, toast cobrindo a faixa e setas no menu. Abertos (baixo): recusa com mensagem não confirma o envio. Nome clicável enquanto toca: resolvido no polimento.
- Polimento de UI e animações (14/12/2026 13:36, pedido do Renan após o teste real): faixa com 52 px em todos os estados, transição de cor ao atender, ponto pulsando só ao chamar, telefone do Atender balançando, saída de 150 ms, botão ocupado sem piscar, hover em Atender/Encerrar, nome clicável ao tocar; code-review high --fix: menu fecha no 2º clique, Esc devolve o foco, "Padrão do sistema" sempre no seletor (e `alsa:default` fora da lista), nome longo com reticências. Provas: medidas no Chromium headless e prints; animação real no Windows não vista.

## Retro
-
