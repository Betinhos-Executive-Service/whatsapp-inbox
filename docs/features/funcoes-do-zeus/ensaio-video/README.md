# ENSAIO do vídeo (descartável)

Código de medida, fora do build do app e do CI. Resultado e conclusões: `../ensaio-video.md`. Nada aqui conecta no WhatsApp nem usa câmera real.

- `rust/`: cargo separado (`[workspace]` vazio). `tests/ida_e_volta.rs` codifica, empacota (RTP e SRTP da `whatsapp-rust` 0.8.0), desempacota e decodifica; `tests/api_080.rs` só compila se a API de vídeo existir; `src/bin/quadros.rs` empurra os quadros por WebSocket.
- `pagina/index.html` desenha e mede; `pagina/sondagem.html` pergunta ao motor o que ele sabe (H.264, câmera).
- `webkit-host.c` abre a página no WebKitGTK do sistema; `medir.mjs` roda tudo e imprime.

Precisa de Rust, `cmake`, `nasm` (opcional, acelera o openh264), `libwebkit2gtk-4.1-dev`, `Xvfb` e o Playwright desta VM.

```sh
cd docs/features/funcoes-do-zeus/ensaio-video
export CARGO_TARGET_DIR=/tmp/ensaio-video-alvo      # ~7 min na primeira vez
(cd rust && cargo test -- --nocapture --test-threads=1)
(cd rust && cargo build)

$CARGO_TARGET_DIR/debug/quadros 39417 "$PWD/pagina" & echo $! > /tmp/quadros.pid
node medir.mjs chromium 39417                       # todos os casos, ~90 s

gcc -O2 -o /tmp/webkit-host webkit-host.c $(pkg-config --cflags --libs webkit2gtk-4.1)
Xvfb :97 -screen 0 1400x1000x24 & echo $! > /tmp/xvfb.pid
DISPLAY=:97 WEBKIT_HOST=/tmp/webkit-host node medir.mjs webkit 39417
node medir.mjs chromium 39417 2d:1280:720:25        # um caso: modo:largura:altura:fps

kill $(cat /tmp/quadros.pid) $(cat /tmp/xvfb.pid)
```

No Windows do Renan: `cargo run --bin quadros -- 39417 ..\pagina` em `rust/` e abrir `http://127.0.0.1:39417/sondagem` e `/?modo=webgl&w=1280&h=720&fps=25` no Edge (mesmo motor do WebView2, mas não é o WebView2 dentro do app).
