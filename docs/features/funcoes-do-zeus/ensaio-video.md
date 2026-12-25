# Ensaio técnico: chamada de vídeo 1:1 no app Tauri

25/12/2026, VM Linux (4 núcleos, sem GPU, sem câmera, sem conta). **[F]** fato verificado · **[I]** inferência · **[P]** palpite. Código dos ensaios (descartável, fora da `main`): branch `claude/video-ensaio`, pasta `docs/features/funcoes-do-zeus/ensaio-video/`. "wr" = `whatsapp-rust-0.8.0`, "wc" = `wacore-0.8.0` (registro do cargo); "Zeus" = `/home/user/RenanInbox`.

**Resposta: cabe, com a UI no webview.** Codec e câmera nativos em Rust (caminho A) e quadros prontos por WebSocket local. A 0.8.0 basta para começar, com dois defeitos conhecidos de vídeo. Nenhuma chamada real foi feita, e o WebView2 não foi medido.

## 1. Transporte: a 0.8.0 tem tudo o que a API precisa
**[F]** `tests/api_080.rs` compila chamando cada símbolo com os tipos certos:

| Precisa de | Na 0.8.0 |
|---|---|
| Ligar e atender com vídeo | `.video(source, sink)` (wr `voip/facade.rs:180`); a oferta traz `is_video` |
| Voz → vídeo, aceitar o pedido do outro | `start_video` :4535, `accept_video` :4549 (pedido expira em 5 s, :3531), `re_request_video_upgrade` |
| Desligar e religar a câmera | `stop_video` :4695, `resume_video` :4736 |
| Rotação | `VideoFrame.orientation` (chega), `set_video_orientation` :4464 (sai) |
| Quadro-chave | `request_peer_keyframe` :4580; `CallEvent::VideoKeyframeNeeded` pede o nosso |
| Quadros | H.264 Annex-B inteiro nos dois sentidos (`voip/video.rs`); RTP, SRTP, NACK e remontagem são dela |
| Banda | Só entrega os dados (`RtcpReceived`, `OutboundMediaDropped`, `media_stats`). **Escolher a taxa é do app** (Zeus `video_rate.rs`) |

**[F] A anotação antiga está vencida:** FEC para iPhone e pacing já estão na 0.8.0 (`set_video_fec` :4594, ligado por padrão; pacer em wc `voip/driver.rs:686-714`). A 0.8.0 (29/11) é ancestral do rev do Zeus (`3f8915e8`, 11/12), que tem 85 commits a mais e os mesmos métodos de vídeo.

O que falta na 0.8.0 para vídeo **[F: diffs lidos]**:

| Correção | Está em | Sem ela |
|---|---|---|
| Imagem que repete o timestamp RTP da anterior, sem deslocamento que as separe (`0b5e92fa`) | Zeus, 0.9.0 | A 2ª é descartada (reproduzido: `1a entregue=true 2a entregue=false`). A biblioteca cita timestamps repetidos em iPhone (wc `h264.rs:673`); com que frequência este caso ocorre, não sei. Efeito: imagem parada até o quadro-chave |
| Rotação da sinalização no sentido certo (`4f233642`) | Zeus, 0.9.0 | Vídeo do celular deitado pode sair de cabeça para baixo quando o quadro não traz a rotação |
| Relatório de recepção com a nossa câmera desligada (`61aefd36`) | **só 0.9.0** (nem o Zeus tem) | A 0.8.0 só relata vídeo enquanto envia (wc `voip/engine.rs:3074`). Segundo o comentário da correção, o outro lado cai para 600 kbit/s após uns 2 min. Atinge "só receber" e "sem câmera" |

**Achado:** a **0.9.0 está no crates.io** (commit de 18/12). Numa cópia fora do repo, o `inbox-wa` compila com ela sem mudar uma linha e passa nos 36 testes. Ela traz migrações novas no banco da sessão do WhatsApp: voltar para a 0.8.0 depois não foi testado. Não apliquei nada.

## 2. Codec
**[F]** H.264 Constrained Baseline, SPS/PPS repetidos, até 1280×720 a 20 fps e ~2 Mbit/s (wr `voip/video.rs:4-6`); a oferta anuncia só `H264` (wc `stanza/call.rs:970`). O `openh264` gera isso: `perfil 66 restricoes 0xc0`.

| | A. Nativo (recomendado) | B. Webview faz câmera e codec | C. Câmera no webview, codec nativo |
|---|---|---|---|
| Dependências | `openh264` 0.9 (BSD-2), `nokhwa` 0.10 (Apache-2.0, Windows), `linuxvideo` 0.3 (0BSD) | nenhuma | `openh264` |
| Linux | Funciona (medido) | **Não funciona aqui:** WebKitGTK 2.52.6 responde `No GStreamer encoder found for codec avc1.42E01F` e o mesmo para decodificar; dependeria de plugin GStreamer extra | Câmera abre (testado com a simulada); sem `MediaStreamTrackProcessor`, copiar o quadro custa mais |
| Windows | `openh264` no MSVC: o CI do Zeus compila em `windows-latest`; aqui não verifiquei. `nokhwa` passou em `cargo check` para `windows-gnu` | Não verificado no WebView2 | Não verificado |
| App minimizado | Segue: não depende da página | **Para [I]:** o app esconde as páginas ao minimizar (`inbox-desktop/src/main.rs:169-180`) | Mesmo problema na câmera |
| Tamanho | Até ~0,9 MB (soma das seções do `openh264`; antes do descarte do linker) | 0 | Até ~0,9 MB |
| CPU e atraso | Medidos abaixo | Menor se houver GPU | Entre os dois |
| Risco | Médio: câmera por sistema | Alto: dois motores, um sem H.264 | Médio/alto |

**[F]** O `openh264` compila do fonte embutido (feature `source`, padrão), sem baixar binário da Cisco; `nasm` é opcional e dá até 3× de velocidade. **Patente:** a cobertura da Cisco vale para o binário dela, não para o compilado do fonte. O Zeus compila do fonte. É decisão do dono, não parecer jurídico.

Ida e volta com quadro sintético, codificar → RTP+SRTP da 0.8.0 → decodificar:
```
640x480@30: codificar p50 3.2 p95 3.9 ms | RTP+SRTP ida e volta p50 0.04 ms | decodificar p50 1.0 p95 1.5 ms | 827 kbit/s | PSNR min 29.4 dB
960x540@25: codificar p50 4.4 p95 6.8 ms | RTP+SRTP ida e volta p50 0.07 ms | decodificar p50 1.6 p95 2.1 ms | 1289 kbit/s | PSNR min 30.4 dB
1280x720@25: codificar p50 8.0 p95 12.4 ms | RTP+SRTP ida e volta p50 0.09 ms | decodificar p50 2.7 p95 4.1 ms | 1874 kbit/s | PSNR min 29.3 dB
```
**Perda (V6).** Sumindo um quadro ou só um pacote, o `openh264` devolveu **erro** em todos os quadros até o próximo IDR (6 a 8 quadros), sem entregar imagem estragada. O Zeus relata o contrário em chamada real (blocos borrados sem erro, `call_video_loss.rs:3-8`). Não reproduzi; o fluxo do celular é diferente do sintético. Portar o detector (~220 linhas) é o seguro.

## 3. Tela: WebSocket binário local, fora do SSE
Servidor Rust com o caminho inteiro → WebSocket → canvas. "Atraso" vai de antes de codificar até o desenho terminar na página. Em cada medida, o número gravado na imagem foi lido de volta da tela em 8 a 16 quadros: **0 errados**.

| Motor | Caso | fps na tela | Atraso p50 / p95 | Maior intervalo |
|---|---|---|---|---|
| WebKitGTK 2.52.6 | 640×480@15 WebGL | 15 | 17 / 25 ms | 83 ms |
| WebKitGTK 2.52.6 | 640×480@30 WebGL | 30 | 18 / 25 ms | 50 ms |
| WebKitGTK 2.52.6 | 1280×720@25 WebGL | 24,9–25 | 36–38 / 48–50 ms | 69 ms |
| WebKitGTK 2.52.6 | 1280×720@25 canvas 2D | 25 | 32 / 45 ms | 66 ms |
| Chromium 159 sem janela | 640×480@15 WebGL | 15 | 21 / 26 ms | 76 ms |
| Chromium 159 sem janela | 640×480@30 WebGL | 30 | 27 / 30 ms | 41 ms |
| Chromium 159 sem janela | 1280×720@25 WebGL | 24,5–24,9 | 48–55 / 68–81 ms | 66 ms |
| Chromium 159 sem janela | 1280×720@25 canvas 2D | 25 | 34–35 / 49–50 ms | 68 ms |

- Banda local: 13,8 MB/s em 480p30 e 34,6 MB/s em 720p25. Processo Rust: 20% e 46% de um núcleo. SSE em paralelo: p95 de 0,1 a 10 ms no WebKitGTK e até 31 ms no Chromium com 720p WebGL.
- Com a VM ocupada compilando, 720p WebGL no WebKitGTK caiu para **18 fps** (p95 97 ms). PC fraco e ocupado é o risco; a saída é enviar ao webview no tamanho em que o painel desenha.
- **Vale:** o canal e o desenho aguentam sem GPU, e o WebKitGTK é a mesma série do Ubuntu 24.04 do CI. **Não vale:** WebView2, tela real, rede, câmera, e dois destinos ao mesmo tempo. O Chromium só se parece com o WebView2.
- Desenho: WebGL com o I420 direto, e canvas 2D se faltar WebGL. Quadro velho é descartado (só o último fica na fila), para o atraso não crescer. O `axum` já existe no app; falta a feature `ws`.
- Descartados sem medir: `tauri::ipc::Channel` (prende o servidor ao Tauri; a página é origem remota) e protocolo próprio (pedido por quadro).
- **Segurança, obrigatório:** o `guard` só confere `Origin` fora do GET (`inbox-server/src/http.rs:88`) e WebSocket abre por GET. Sem conferir `Origin` nessa rota, um site aberto no navegador do mesmo PC poderia ler o vídeo.

## 4. Janela flutuante
- **[F]** Segunda `WebviewWindow` com `always_on_top`, sem moldura e fora da barra de tarefas: o app já faz isso no popup de atualização (`inbox-desktop/src/splash.rs:42-54`).
- Página própria do servidor local (ex.: `/?janela=video`) com seu próprio WebSocket; por ser outra janela, não some com as páginas da principal. Arrastar pede a permissão `core:window:allow-start-dragging` e uma capability para a janela nova (hoje só `main`/`acct-*`).
- Abre ao perder o foco com vídeo ativo, fecha ao voltar. O tratador de `Focused(true)` existe; falta o `false`. Não chamar `set_focus` nela (o app já teve defeito de foco, v0.0.170).
- **[F]** Linux: no X11 o "sempre por cima" é um pedido ao gerenciador; no **Wayland não é suportado** (`tao-0.38.0/src/window.rs:239-240`). A janela abre, mas pode ficar atrás. Opções: aceitar e avisar, ou rodar por XWayland (não testado).

## 5. Câmera
- **[F]** O webview já tem câmera liberada para a página local (`policy.rs:19`, usada em "Tirar foto"). No caminho A a câmera é do Rust: não há pergunta de permissão, só a do Windows ("permitir que apps da área de trabalho acessem a câmera"). Bloqueada, tem de virar aviso claro.
- Escolha: lista nativa em Configurações → Chamadas. Os ids não são os do webview, então a câmera de "Tirar foto" não é herdada.
- Sem câmera ou em uso: a chamada segue recebendo (o Zeus entrega uma fonte vazia, `calls.rs:1004`). "Tirar foto" e a chamada podem disputar a câmera.
- Proposta de privacidade: câmera só abre ao ligar ou atender com vídeo; selo "Câmera ligada" no painel, na faixa e na flutuante; **bloquear o app desliga a câmera e esconde a flutuante, mantendo o áudio**; minimizar mantém; a prévia de teste para sozinha em 2 min (como no Zeus).

## 6. O que dá para provar onde
| Na nuvem / CI | Só no PC do Renan |
|---|---|
| Ida e volta do codec com quadro sintético nos dois sistemas; estados com o `WaClient` falso; WebSocket (origem recusada, descarte de quadro velho); controle de banda com relatórios simulados; painel e flutuante em print | Chamada real (Android **e** iPhone), câmera real, luz da câmera, fluidez no WebView2, sempre por cima, rede ruim, eco com vídeo |

## 7. Plano em fatias (estimativa: ~3.300 linhas em 6 PRs)
| PR | Entrega para quem usa | Cenários | Dependências | Risco | Prova automática | Linhas |
|---|---|---|---|---|---|---|
| 1 | Nada visível: decodificador, aceitar oferta de vídeo sem câmera, pedir quadro-chave, segurar imagem na perda, WebSocket | V6 (receber) | `openh264`, `axum/ws` | Médio: MSVC | Ida e volta com perda; origem estranha → 403 | ~600 |
| **2** | **Atender e ver o contato** no painel C, com Ampliar. **Primeira chamada real** | V2, V7 (recebida) | — | Médio: WebView2 | Quadros do servidor falso no painel, número lido da tela, print | ~500 |
| 3 | Escolher e testar a câmera em Configurações | V8 | `nokhwa` (Windows), `linuxvideo` (Linux) | **Alto:** varia por aparelho | Conversão de formatos (NV12, YUYV, MJPEG); sem câmera → aviso | ~600 |
| 4 | Ligar com vídeo, própria câmera em miniatura, ligar/desligar/trocar, voz → vídeo | V1, V3, V4, V7 (feita) | — | Alto: sinalização real | Máquina de estados; câmera falsa até o WebSocket | ~600 |
| 5 | Qualidade acompanha a rede | V6 (enviar) | — | Médio | Relatórios simulados: cai com perda, sobe limpo | ~600 |
| 6 | Janela flutuante | V5 | — | Médio: foco, Wayland | Estado abrir/fechar; print da página | ~400 |

O PR 5 só cabe em ~600 linhas simplificado: o `video_rate.rs` do Zeus tem 1.468 (580 de teste). Copiado inteiro, vira dois PRs. Código portado leva o aviso MIT do Zeus; o arquivo de licenças de terceiros ainda não existe no repo. O prazo depende mais do CI e das chamadas reais do Renan do que da escrita; não estimei dias.

## 8. Veredito
**Vale fazer, parando no PR 2 para decidir.** Ele responde com chamada real o que a nuvem não responde (WebView2 fluido, iPhone sem travar) antes de gastar com câmera.
- **Ponto mais fraco:** nada foi provado contra um celular nem no WebView2. Depois, a câmera no Windows (PR 3).
- **Mais barato:** só receber (PRs 1 e 2, ~1.100 linhas, um terço do total). Na 0.8.0 é justamente o caso em que a imagem do outro pode cair após ~2 min; combina com a 0.9.0. Adiar a flutuante poupa só ~400 linhas. Só enviar não compensa: tem o risco da câmera e não mostra o contato.
- **Se o WebView2 travar no PR 2:** reduzir o quadro ao tamanho do painel; depois mandar o H.264 direto ao `VideoDecoder` só no Windows (no Chromium daqui: 14 ms de atraso p50 em 480p30 e 0,1 MB/s); por último, janela nativa.

**Não verificado:** chamada real; WebView2; `openh264` no MSVC deste repo; câmera física; AppImage; ida e volta de versão no banco da sessão.
