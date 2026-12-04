import { createHash } from "node:crypto";
import { mkdirSync } from "node:fs";
import { readFile, rename, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { MediaRef } from "./text.ts";

const EXT: Record<string, string> = {
  "image/jpeg": "jpg",
  "image/png": "png",
  "image/webp": "webp",
  "video/mp4": "mp4",
  "audio/ogg": "ogg",
  "audio/mpeg": "mp3",
  "audio/mp4": "m4a",
  "audio/webm": "webm",
  "image/gif": "gif",
  "video/webm": "webm",
  "application/pdf": "pdf",
};

/** Tipo de uma mídia dentro de um álbum do WhatsApp (só foto e vídeo entram), ou null. */
export function albumKind(mimetype: string): "image" | "video" | null {
  const base = mimetype.split(";")[0].trim().toLowerCase();
  if (base.startsWith("image/") && base !== "image/gif" && base !== "image/svg+xml") return "image";
  if (base === "video/mp4") return "video";
  return null;
}

/**
 * Cabeçalho do álbum: quantas fotos e vídeos vêm a seguir. Lança se tiver menos de 2 itens
 * ou algo que não seja foto/vídeo (figurinha, áudio, documento, GIF).
 */
export function albumCounts(mimetypes: string[]): { expectedImageCount: number; expectedVideoCount: number } {
  if (mimetypes.length < 2) throw new Error("Álbum precisa de pelo menos 2 fotos ou vídeos.");
  let expectedImageCount = 0;
  let expectedVideoCount = 0;
  for (const mimetype of mimetypes) {
    const kind = albumKind(mimetype);
    if (kind === "image") expectedImageCount++;
    else if (kind === "video") expectedVideoCount++;
    else throw new Error("Álbum só leva fotos e vídeos.");
  }
  return { expectedImageCount, expectedVideoCount };
}

function mediaFile(dir: string, chatJid: string, id: string, mimetype: string): string {
  const name = createHash("sha256").update(`${chatJid}|${id}`).digest("hex").slice(0, 32);
  return join(dir, `${name}.${EXT[mimetype.split(";")[0]] ?? "bin"}`);
}

/** Guarda no disco a mídia que o próprio app enviou: abrir depois não baixa de novo. */
export async function cacheMedia(dir: string, chatJid: string, id: string, mimetype: string, body: Buffer): Promise<void> {
  const file = mediaFile(dir, chatJid, id, mimetype);
  mkdirSync(dir, { recursive: true });
  await writeFile(`${file}.part`, body);
  await rename(`${file}.part`, file);
}

/**
 * Baixa e decifra a mídia uma vez e guarda em data/media; as próximas aberturas vêm do disco.
 * Mídia muito antiga pode ter expirado no WhatsApp: aí o download falha com 404/410 e, com
 * `reupload`, o celular é pedido para subir o arquivo de novo antes de uma segunda tentativa.
 */
type Loaded = { body: Buffer; mimetype: string; fileName: string | null };
/** Pede ao celular para reenviar a mídia ao servidor; devolve o caminho novo. */
export type Reupload = (ref: MediaRef) => Promise<{ directPath: string; url: string }>;
type Download = (ref: MediaRef) => Promise<Buffer>;
const inflight = new Map<string, Promise<Loaded>>();

export function loadMedia(dir: string, chatJid: string, id: string, refJson: string, reupload?: Reupload, download: Download = downloadRef): Promise<Loaded> {
  const key = `${dir}|${chatJid}|${id}`;
  let job = inflight.get(key);
  if (!job) {
    job = fetchMedia(dir, chatJid, id, refJson, download, reupload).finally(() => inflight.delete(key));
    inflight.set(key, job);
  }
  return job;
}

/** O servidor de mídia do WhatsApp responde 404/410 quando o arquivo já saiu de lá. */
export function isExpiredMedia(error: unknown): boolean {
  const e = error as { status?: unknown; output?: { statusCode?: unknown } } | null;
  const status = e?.status ?? e?.output?.statusCode;
  return status === 404 || status === 410;
}

async function downloadRef(ref: MediaRef): Promise<Buffer> {
  const { downloadContentFromMessage } = await import("@whiskeysockets/baileys");
  const stream = await downloadContentFromMessage(
    { mediaKey: Buffer.from(ref.mediaKey, "base64"), directPath: ref.directPath, url: ref.url },
    ref.type,
  );
  const chunks: Buffer[] = [];
  for await (const chunk of stream) chunks.push(chunk as Buffer);
  return Buffer.concat(chunks);
}

async function fetchMedia(dir: string, chatJid: string, id: string, refJson: string, download: Download, reupload?: Reupload): Promise<Loaded> {
  const ref = JSON.parse(refJson) as MediaRef;
  const file = mediaFile(dir, chatJid, id, ref.mimetype);
  try {
    return { body: await readFile(file), mimetype: ref.mimetype, fileName: ref.fileName };
  } catch {
    // ainda não está no disco
  }
  let body: Buffer;
  try {
    body = await download(ref);
  } catch (error) {
    if (!reupload || !isExpiredMedia(error)) throw error;
    body = await download({ ...ref, ...(await reupload(ref)) });
  }
  mkdirSync(dir, { recursive: true });
  await writeFile(`${file}.part`, body);
  await rename(`${file}.part`, file);
  return { body, mimetype: ref.mimetype, fileName: ref.fileName };
}
