// Tradução automática de mensagens: detecção local do idioma (sem dependência nem chamada de rede),
// prompt e leitura da resposta da IA, e cache em disco por conversa e mensagem (data/translations).
import { mkdirSync } from "node:fs";
import { readdir, readFile, rename, writeFile } from "node:fs/promises";
import { join } from "node:path";
import type { Prompt } from "./ai.ts";

/** Idiomas aceitos (ISO 639-1) e seus nomes em pt-BR, na ordem da lista das Configurações. */
export const LANGUAGES = {
  pt: "português",
  en: "inglês",
  es: "espanhol",
  fr: "francês",
  it: "italiano",
  de: "alemão",
  zh: "chinês",
  ja: "japonês",
  ar: "árabe",
  ru: "russo",
} as const;
export type LanguageCode = keyof typeof LANGUAGES;
export const LANGUAGE_CODES = Object.keys(LANGUAGES) as [LanguageCode, ...LanguageCode[]];
export const DEFAULT_LANGUAGE: LanguageCode = "pt";
export const isLanguage = (v: unknown): v is LanguageCode => typeof v === "string" && Object.hasOwn(LANGUAGES, v);

/** Menos letras que isso não vale uma chamada à IA ("ok", "bom dia", "thanks"). */
const MIN_LETTERS = 12;
/** Escritas sem espaço entre palavras dizem muito em poucos caracteres. */
const MIN_LETTERS_CJK = 4;
/** Detecção incerta: abaixo disso não vale chamar a IA. */
const MIN_WORDS_UNCERTAIN = 6;

// Palavras comuns por idioma. Ficam de fora as que se repetem em mais de um idioma (de, que, no, la, me...).
const STOPWORDS: Record<"pt" | "en" | "es" | "fr" | "it" | "de", string> = {
  pt: "não você voce está estou obrigado obrigada bom boa tudo bem pra então também já são tem vou preciso gostaria com uma mais os dia tarde noite seu sua meu minha nosso hoje amanhã aqui ele ela isso esse essa foi ser só até às ao dos das em olá oi pode podem posso poderia confirmar confirma confirmo horário horas hora qual quais quanto quando onde sim favor desculpe desculpa chegada saída reserva motorista carro viagem voo endereço combinado certo perfeito ótimo claro ainda ficou fica estava estamos estão temos tenho",
  en: "the and you your is are was we they have has with for this that what will would please thank thanks hello hi need can could from not be to of it my our at tomorrow today pickup airport flight hotel when where how just but if on good morning evening do does did am here there time confirm confirmed booking driver car trip arrive arrival address yes no thanks okay sure great about after before",
  es: "el los las y pero muy más hola gracias buenos buenas días necesito quiero puedo estoy mañana hoy aquí usted tengo tiene hay por favor su mi nos está están cuando donde cómo también sí claro vale perfecto reserva conductor viaje vuelo dirección hora llegada puede pueden podría confirmar",
  fr: "les des une et est je vous nous pas pour dans avec cette mais bonjour merci plaît besoin voudrais demain suis sont très aussi où comment votre notre mon mes ça il elle oui d'accord réservation chauffeur voiture voyage vol adresse heure arrivée pouvez confirmer",
  it: "il lo gli che non per sono è ho ha ciao grazie buongiorno buonasera prego vorrei bisogno domani oggi molto anche come quando dove questo questa mio mia nostro vostro più già sì va bene perfetto prenotazione autista macchina viaggio volo indirizzo ora arrivo può confermare",
  de: "der die das und ist nicht ich du sie wir ihr mit für von auf ein eine einen bitte danke hallo guten morgen tag abend brauche möchte können heute hier auch aber wie wann wo noch dass sind haben habe ja nein gut genau fahrer auto fahrt flug adresse uhr ankunft können bestätigen reservierung",
};
const WORDS = Object.entries(STOPWORDS).map(([lang, list]) => [lang, new Set(list.split(" "))] as const);

const letters = (text: string) => text.match(/\p{L}/gu)?.length ?? 0;
const count = (text: string, re: RegExp) => text.match(re)?.length ?? 0;
const stripLinks = (text: string) => text.replace(/(?:https?:\/\/|www\.)\S+/gi, " ");

/** Idioma provável do texto, ou null se incerto. Escrita Unicode primeiro; depois palavras comuns. */
export function detectLanguage(text: string): string | null {
  const t = stripLinks(text);
  const total = letters(t);
  if (!total) return null;
  const share = (re: RegExp) => count(t, re) / total;
  if (share(/[\p{Script=Hiragana}\p{Script=Katakana}]/gu) >= 0.1) return "ja";
  if (share(/\p{Script=Han}/gu) >= 0.3) return "zh";
  if (share(/\p{Script=Arabic}/gu) >= 0.3) return "ar";
  if (share(/\p{Script=Cyrillic}/gu) >= 0.3) return "ru";

  const lower = t.toLowerCase();
  const tokens = lower.match(/\p{L}+/gu) ?? [];
  const score: Record<string, number> = {};
  for (const [lang, set] of WORDS) score[lang] = tokens.filter((w) => set.has(w)).length;
  // Letras que só existem (ou quase) em um idioma.
  if (/[ñ¿¡]/.test(lower)) score.es += 2;
  if (/ß/.test(lower)) score.de += 2;
  if (/[ãõ]/.test(lower)) score.pt += 2;
  const ranked = Object.entries(score).sort((a, b) => b[1] - a[1]);
  const [best, second] = ranked;
  return best[1] >= 2 && best[1] > second[1] ? best[0] : null;
}

/** Vale chamar a IA para traduzir esta mensagem recebida para `target`? */
export function shouldTranslate(text: string, target: string): boolean {
  const t = stripLinks(text);
  const n = letters(t);
  const detected = detectLanguage(t);
  const min = detected === "zh" || detected === "ja" ? MIN_LETTERS_CJK : MIN_LETTERS;
  if (n < min) return false;
  if (detected) return detected !== target;
  // Incerto: a IA só decide em texto com 6+ palavras; o cache guarda "não precisa".
  return (t.match(/\p{L}+/gu)?.length ?? 0) >= MIN_WORDS_UNCERTAIN;
}

/** Idioma dominante de várias mensagens (as últimas do contato); null se nenhuma deu para detectar. */
export function dominantLanguage(texts: string[]): string | null {
  const votes = new Map<string, number>();
  for (const text of texts) {
    const lang = detectLanguage(text);
    if (lang) votes.set(lang, (votes.get(lang) ?? 0) + 1);
  }
  const ranked = [...votes].sort((a, b) => b[1] - a[1]);
  if (ranked.length && (ranked.length === 1 || ranked[0][1] > ranked[1][1])) return ranked[0][0];
  // Mensagens curtas demais sozinhas: juntas costumam dizer mais.
  return detectLanguage(texts.join("\n"));
}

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

export async function saveTranslation(dir: string, jid: string, id: string, value: Translation): Promise<void> {
  const target = file(dir, jid, id);
  mkdirSync(join(dir, safe(jid)), { recursive: true });
  await writeFile(`${target}.part`, JSON.stringify(value), "utf8");
  await rename(`${target}.part`, target);
}
