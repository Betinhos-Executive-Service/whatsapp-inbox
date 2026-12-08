// Idiomas aceitos e detecção local do idioma, sem dependência nem chamada de rede. Módulo puro (sem node:*):
// o servidor e a interface (botão "Traduzir" do balão) usam a mesma regra.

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
export const MIN_LETTERS = 12;
/** Escritas sem espaço entre palavras dizem muito em poucos caracteres. */
const MIN_LETTERS_CJK = 4;
/** Detecção incerta: abaixo disso não vale chamar a IA. */
const MIN_WORDS_UNCERTAIN = 6;

// Palavras comuns por idioma. Ficam de fora as que se repetem em mais de um idioma (de, que, no, la, me...).
const STOPWORDS: Record<"pt" | "en" | "es" | "fr" | "it" | "de", string> = {
  pt: "não você voce está estou obrigado obrigada bom boa tudo bem pra então também já são tem vou preciso gostaria com uma mais os dia tarde noite seu sua meu minha nosso hoje amanhã aqui ele ela isso esse essa foi ser só até às ao dos das em olá oi pode podem posso poderia confirmar confirma confirmo horário horas hora qual quais quanto quando onde sim favor desculpe desculpa chegada saída reserva motorista carro viagem voo endereço combinado certo perfeito ótimo claro ainda ficou fica estava estamos estão temos tenho do na nas pelo pela sairá depois agora",
  en: "the and you your is are was we they have has with for this that what will would please thank thanks hello hi need can could from not be to of it my our at tomorrow today pickup airport flight when where how just but if on good morning evening does did am here there time confirm confirmed booking driver car trip arrive arrival address yes thanks okay sure great about after before",
  es: "el los las y pero muy más hola gracias buenos buenas días necesito quiero puedo estoy mañana hoy aquí usted tengo tiene hay por favor su mi nos está están cuando donde cómo también sí claro vale perfecto reserva conductor viaje vuelo dirección hora llegada puede pueden podría confirmar",
  fr: "les des une et est je vous nous pas pour dans avec cette mais bonjour merci plaît besoin voudrais demain suis sont très aussi où comment votre notre mon mes ça il elle oui d'accord réservation chauffeur voiture voyage vol adresse heure arrivée pouvez confirmer",
  it: "il lo gli che non per sono è ho ha ciao grazie buongiorno buonasera prego vorrei bisogno domani oggi molto anche come quando dove questo questa mio mia nostro vostro più già sì va bene perfetto prenotazione autista macchina viaggio volo indirizzo ora arrivo può confermare",
  de: "der die das und ist nicht ich du sie wir ihr mit für von auf ein eine einen bitte danke hallo guten morgen tag abend brauche möchte können heute hier auch aber wie wann wo noch dass sind haben habe ja nein gut genau fahrer auto fahrt flug adresse uhr ankunft können bestätigen reservierung",
};
const WORDS = Object.entries(STOPWORDS).map(([lang, list]) => [lang, new Set(list.split(" "))] as const);

export const letters = (text: string) => text.match(/\p{L}/gu)?.length ?? 0;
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

/** Texto traduzível de uma recebida: o próprio texto, ou a legenda da mídia (sem o rótulo "[Imagem]" e sem
 *  o nome do arquivo). Vazio quando não há o que traduzir (enviada, apagada, sem texto, chamada etc.). */
export function translatableText(m: { fromMe: boolean; deleted?: boolean; kind: string; text: string; media: { fileName: string | null } | null }): string {
  if (m.fromMe || m.deleted) return "";
  if (!m.media) return m.kind === "text" ? m.text.trim() : "";
  let caption = m.text.replace(/^\[[^\]]+\]\s*/, "");
  const fileName = m.media.fileName;
  if (fileName && caption.startsWith(fileName)) caption = caption.slice(fileName.length);
  return caption.trim();
}
