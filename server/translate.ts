// Tradução de mensagens: prompt e leitura da resposta da IA e cache em disco por conversa e mensagem
// (data/translations). A detecção do idioma fica em lang.ts (também usada pela interface).
import { mkdirSync } from "node:fs";
import { readdir, readFile, rename, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { Prompt } from "./ai.ts";
import { isLanguage, LANGUAGES } from "./lang.ts";

export { DEFAULT_LANGUAGE, detectLanguage, dominantLanguage, isLanguage, LANGUAGE_CODES, LANGUAGES, shouldTranslate, translatableText, type LanguageCode } from "./lang.ts";

const RULES = `Preserve emojis, nomes próprios, números, horários, endereços, links, quebras de linha e a formatação do WhatsApp (*negrito*, _itálico_). Não explique, não acrescente nem omita informações.`;

/** Recebida: traduz para o idioma padrão. Se já estiver nele, devolve texto vazio. */
export function translateIncomingPrompt(text: string, target: string): Prompt {
  const name = isLanguage(target) ? LANGUAGES[target] : target;
  return {
    system: `Você traduz mensagens de WhatsApp. Traduza para ${name}. ${RULES}
Responda só com JSON neste formato: {"from":"<código ISO 639-1 do idioma original>","text":"<tradução>"}. Se a mensagem já estiver em ${name}, responda {"from":"${target}","text":""}.`,
    user: text,
  };
}

/** Envio: traduz o que a pessoa escreveu para o idioma do contato, mantendo o tom. */
export function translateOutgoingPrompt(text: string, target: string): Prompt {
  const name = isLanguage(target) ? LANGUAGES[target] : target;
  return {
    system: `Você traduz mensagens de WhatsApp que eu vou enviar a um contato. Traduza para ${name}, mantendo o tom (formal ou informal) e o sentido do original. ${RULES}
Responda só com JSON neste formato: {"from":"<código ISO 639-1 do idioma original>","text":"<tradução>"}. Se o texto já estiver em ${name}, devolva-o igual em "text".`,
    user: text,
  };
}

/** Lê o JSON da IA, com tolerância a cercas ```json e texto antes ou depois. */
export function parseTranslation(raw: string): { from: string; text: string } {
  const start = raw.indexOf("{");
  const end = raw.lastIndexOf("}");
  let data: Record<string, unknown> = {};
  try {
    data = JSON.parse(start >= 0 && end > start ? raw.slice(start, end + 1) : raw) as Record<string, unknown>;
  } catch {
    throw new Error("A IA não devolveu uma tradução legível. Tente de novo.");
  }
  if (typeof data.text !== "string") throw new Error("A IA não devolveu uma tradução legível. Tente de novo.");
  const from = typeof data.from === "string" ? data.from.trim().toLowerCase().slice(0, 2) : "";
  return { from, text: data.text.trim() };
}

// ---- cache em disco: data/translations/<jid>/<id>.json

/** `text` vazio = a mensagem não precisava de tradução (já no idioma alvo): não chama a IA de novo. */
export type Translation = { from: string; to: string; text: string };

const safe = (part: string) => part.replace(/[^\w@.-]/g, "_").replace(/^\.+/, "_");
const file = (dir: string, jid: string, id: string) => join(dir, safe(jid), `${safe(id)}.json`);

export async function cachedTranslation(dir: string, jid: string, id: string): Promise<Translation | null> {
  const raw = await readFile(file(dir, jid, id), "utf8").catch(() => null);
  try {
    const data = raw ? (JSON.parse(raw) as Partial<Translation>) : null;
    return data && typeof data.text === "string" && typeof data.to === "string" ? { from: data.from ?? "", to: data.to, text: data.text } : null;
  } catch {
    return null;
  }
}

/** Traduções em cache da conversa para o idioma `to`, por id da mensagem (só as que têm texto). */
export async function cachedTranslations(dir: string, jid: string, to: string): Promise<Record<string, { from: string; text: string }>> {
  const base = join(dir, safe(jid));
  const out: Record<string, { from: string; text: string }> = {};
  const names = await readdir(base).catch(() => [] as string[]);
  await Promise.all(
    names
      .filter((n) => n.endsWith(".json"))
      .map(async (n) => {
        try {
          const data = JSON.parse(await readFile(join(base, n), "utf8")) as Partial<Translation>;
          if (typeof data.text === "string" && data.text && data.to === to) out[n.slice(0, -5)] = { from: data.from ?? "", text: data.text };
        } catch {
          /* arquivo parcial ou inválido: ignora */
        }
      }),
  );
  return out;
}

let partSeq = 0;
export async function saveTranslation(dir: string, jid: string, id: string, value: Translation): Promise<void> {
  const target = file(dir, jid, id);
  mkdirSync(join(dir, safe(jid)), { recursive: true });
  // Temporário único: a fila automática e o botão podem gravar a mesma mensagem ao mesmo tempo.
  const part = `${target}.${process.pid}.${++partSeq}.part`;
  await writeFile(part, JSON.stringify(value), "utf8");
  await rename(part, target);
}
