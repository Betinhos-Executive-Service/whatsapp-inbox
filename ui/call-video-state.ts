// Lógica pura do vídeo recebido (sem React nem DOM). Contrato: docs/features/chamadas-voz-video/contrato.md.

export type VideoFrame420 = {
  width: number;
  height: number;
  /** Quartos de volta no sentido horário para a imagem ficar em pé (0 a 3). */
  turns: number;
  seq: number;
  y: Uint8Array;
  u: Uint8Array;
  v: Uint8Array;
};

const HEADER = 16;

/** Lê o binário do WebSocket. `null` se o tamanho não bate com o cabeçalho. */
export function parseFrame(buffer: ArrayBuffer): VideoFrame420 | null {
  if (buffer.byteLength < HEADER) return null;
  const view = new DataView(buffer);
  const [width, height, turns, seq] = [0, 4, 8, 12].map((at) => view.getUint32(at, true));
  const luma = width! * height!;
  const chroma = (width! >> 1) * (height! >> 1);
  if (!chroma || turns! > 3 || buffer.byteLength !== HEADER + luma + 2 * chroma) return null;
  return {
    width: width!,
    height: height!,
    turns: turns!,
    seq: seq!,
    y: new Uint8Array(buffer, HEADER, luma),
    u: new Uint8Array(buffer, HEADER + luma, chroma),
    v: new Uint8Array(buffer, HEADER + luma + chroma, chroma),
  };
}

/** Tamanho da imagem já em pé. */
export const uprightSize = (f: Pick<VideoFrame420, "width" | "height" | "turns">) =>
  f.turns % 2 ? { width: f.height, height: f.width } : { width: f.width, height: f.height };

/** De onde, na imagem recebida, vem o ponto (s, t) da imagem em pé. Tudo de 0 a 1, com t para baixo. */
export function sourceCoord(turns: number, s: number, t: number): [x: number, y: number] {
  if (turns === 1) return [t, 1 - s];
  if (turns === 2) return [1 - s, 1 - t];
  if (turns === 3) return [1 - t, s];
  return [s, t];
}

/** Largura pedida ao servidor, em pixels reais. Nunca 0, que significa "tamanho original". */
export const askWidth = (cssWidth: number, ratio: number) => Math.max(2, Math.round(cssWidth * ratio));

/** I420 → RGBA (BT.601, faixa limitada): só para quem não tem WebGL. */
export function toRgba(f: VideoFrame420, out: Uint8ClampedArray): void {
  const half = f.width >> 1;
  const lastRow = (f.height >> 1) - 1;
  for (let line = 0, i = 0; line < f.height; line++) {
    for (let col = 0; col < f.width; col++, i++) {
      const k = Math.min(line >> 1, lastRow) * half + Math.min(col >> 1, half - 1);
      const y = 298 * (f.y[i]! - 16) + 128;
      const u = f.u[k]! - 128;
      const v = f.v[k]! - 128;
      out[i * 4] = (y + 409 * v) >> 8;
      out[i * 4 + 1] = (y - 100 * u - 208 * v) >> 8;
      out[i * 4 + 2] = (y + 516 * u) >> 8;
      out[i * 4 + 3] = 255;
    }
  }
}

/** Espera antes de cada nova tentativa de abrir o vídeo; esgotada a lista, desiste. */
export const RETRY_MS = [500, 1000, 2000, 4000, 8000] as const;
/** Conexão que mostrou imagem e durou isto zera a contagem de tentativas. */
export const STABLE_MS = 5000;
