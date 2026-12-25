// Conexão de imagem com o servidor (vídeo da chamada e prévia da câmera).
// Contrato: docs/features/chamadas-voz-video/contrato.md.
import type { Painter } from "./call-video-draw.ts";
import { askWidth, parseFrame } from "./call-video-state.ts";

/**
 * Pede um quadro, desenha e pede o próximo no quadro de tela seguinte (janela escondida não pede).
 * `close` recebe o texto que o servidor mandou antes de fechar, se mandou. Devolve como encerrar daqui,
 * sem chamar `close`.
 */
export function openFeed(path: string, stage: HTMLElement, paint: Painter, on: { frame: () => void; close: (reason: string | null) => void }) {
  const url = new URL(path, location.href);
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  const socket = new WebSocket(url);
  socket.binaryType = "arraybuffer";
  let next = 0;
  let reason: string | null = null;
  const ask = () => {
    next = requestAnimationFrame(() => {
      if (socket.readyState === WebSocket.OPEN) socket.send(String(askWidth(stage.clientWidth, devicePixelRatio)));
    });
  };
  socket.onopen = ask;
  socket.onmessage = (e: MessageEvent<ArrayBuffer | string>) => {
    if (typeof e.data === "string") {
      reason = e.data;
      return;
    }
    const frame = parseFrame(e.data);
    if (frame) {
      paint(frame);
      on.frame();
    }
    ask();
  };
  socket.onclose = () => {
    cancelAnimationFrame(next);
    on.close(reason);
  };
  return () => {
    socket.onclose = null;
    cancelAnimationFrame(next);
    socket.close();
  };
}
