// Prévia de foto e vídeo para o envio: pixels, miniatura JPEG e duração, como o WhatsApp do celular manda.
// Sem ela a bolha de quem recebe fica cinza e sem proporção até baixar o arquivo.
// O arquivo em si sai intacto (qualidade original); só a miniatura é reduzida.

export type MediaPreview = { width: number; height: number; thumbnail?: string; seconds?: number };

/** Lado maior da miniatura; o WhatsApp Web usa miniaturas pequenas (~100 px) embutidas na mensagem. */
const THUMB_SIDE = 100;
/** Vídeo que não carrega (codec que o navegador não abre) não segura o envio. */
const VIDEO_TIMEOUT = 5000;

/** Tamanho da miniatura mantendo a proporção. */
export function thumbSize(width: number, height: number, side = THUMB_SIDE): { width: number; height: number } {
  const scale = Math.min(1, side / Math.max(width, height));
  return { width: Math.max(1, Math.round(width * scale)), height: Math.max(1, Math.round(height * scale)) };
}

async function jpeg(source: CanvasImageSource, width: number, height: number): Promise<string | undefined> {
  const size = thumbSize(width, height);
  const canvas = document.createElement("canvas");
  canvas.width = size.width;
  canvas.height = size.height;
  const ctx = canvas.getContext("2d");
  if (!ctx) return undefined;
  ctx.drawImage(source, 0, 0, size.width, size.height);
  const url = canvas.toDataURL("image/jpeg", 0.6);
  const data = url.slice(url.indexOf(",") + 1);
  return data || undefined;
}

async function imagePreview(file: Blob): Promise<MediaPreview | null> {
  const bitmap = await createImageBitmap(file);
  try {
    return { width: bitmap.width, height: bitmap.height, thumbnail: await jpeg(bitmap, bitmap.width, bitmap.height) };
  } finally {
    bitmap.close();
  }
}

function videoPreview(file: Blob): Promise<MediaPreview | null> {
  return new Promise((resolve) => {
    const url = URL.createObjectURL(file);
    const video = document.createElement("video");
    let done = false;
    const finish = (value: MediaPreview | null) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      video.removeAttribute("src");
      video.load();
      URL.revokeObjectURL(url);
      resolve(value);
    };
    const timer = setTimeout(() => finish(null), VIDEO_TIMEOUT);
    video.muted = true;
    video.preload = "auto";
    video.playsInline = true;
    video.onerror = () => finish(null);
    video.onloadedmetadata = () => {
      if (!video.videoWidth || !video.videoHeight) return finish(null);
      // Primeiro quadro costuma ser preto: pega um pouco depois do início.
      video.currentTime = Math.min(1, (video.duration || 0) / 4);
    };
    video.onseeked = async () => {
      const seconds = Number.isFinite(video.duration) && video.duration > 0 ? Math.round(video.duration) || 1 : undefined;
      const thumbnail = await jpeg(video, video.videoWidth, video.videoHeight).catch(() => undefined);
      finish({ width: video.videoWidth, height: video.videoHeight, thumbnail, ...(seconds ? { seconds } : {}) });
    };
    video.src = url;
  });
}

/** Prévia de foto (menos GIF e SVG) e vídeo MP4; outros tipos e falhas devolvem null e o envio segue sem ela. */
export async function mediaPreview(file: Blob): Promise<MediaPreview | null> {
  const type = file.type.split(";")[0];
  try {
    if (type.startsWith("image/") && type !== "image/gif" && type !== "image/svg+xml") return await imagePreview(file);
    if (type === "video/mp4") return await videoPreview(file);
  } catch {
    // Formato que o navegador não decodifica (HEIC, por exemplo): vai sem prévia, como antes.
  }
  return null;
}
