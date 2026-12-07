import { useEffect, useState } from "react";
import { api, type AppState, type Message } from "./api.ts";
import { WaText } from "./wa-format.tsx";

type Found = { from: string; text: string };
/** Traduções da sessão (só as que existem). O servidor guarda o cache; aqui chegam em lote por conversa e pelo evento. */
const translations = new Map<string, Found>();
const loadedChats = new Set<string>();
const subscribers = new Set<() => void>();
const notify = () => {
  for (const fn of subscribers) fn();
};

// Um ouvinte só, no módulo: grava mesmo se o balão ainda não está montado e avisa os que estão.
if (typeof window !== "undefined") {
  window.addEventListener("inbox:translation", (e) => {
    const d = (e as CustomEvent<{ chatJid: string; id: string; from: string; text: string }>).detail;
    translations.set(`${d.chatJid}|${d.id}`, { from: d.from, text: d.text });
    notify();
  });
}

/** Busca uma vez por conversa as traduções em cache e junta ao Map (o que chegou pelo evento prevalece). */
function loadChat(jid: string) {
  if (loadedChats.has(jid)) return;
  loadedChats.add(jid);
  api
    .cachedTranslations(jid)
    .then((all) => {
      for (const [id, t] of Object.entries(all)) if (!translations.has(`${jid}|${id}`)) translations.set(`${jid}|${id}`, t);
      notify();
    })
    .catch(() => loadedChats.delete(jid));
}

type TranslateConfig = NonNullable<AppState["translate"]>;
let config: TranslateConfig | null = null;
const listeners = new Set<(c: TranslateConfig | null) => void>();
/** A raiz do app publica o idioma padrão e os nomes dos idiomas; o balão e o campo leem daqui. */
export const publishTranslateConfig = (c: TranslateConfig | undefined) => {
  const langChanged = !!config && !!c && config.lang !== c.lang;
  config = c ?? null;
  // Idioma padrão novo: as traduções guardadas eram para o antigo.
  if (langChanged) {
    translations.clear();
    loadedChats.clear();
    notify();
  }
  for (const fn of listeners) fn(config);
};
export function useTranslateConfig(): TranslateConfig | null {
  const [c, setC] = useState(config);
  useEffect(() => {
    listeners.add(setC);
    setC(config);
    return () => void listeners.delete(setC);
  }, []);
  return c;
}

const MIN_LETTERS = 12;
/** Mensagens curtas ou sem letras (emoji, link, número) nunca são traduzidas. */
const worthTranslating = (m: Message) => !m.fromMe && !m.deleted && !m.media && m.kind === "text" && (m.text.match(/\p{L}/gu)?.length ?? 0) >= MIN_LETTERS;

/** `auto`: exceção da conversa (`chat.autoTranslate`); null segue a opção geral. */
export function Translation({ m, auto }: { m: Message; auto: "on" | "off" | null }) {
  const cfg = useTranslateConfig();
  const on = worthTranslating(m) && auto !== "off" && (auto === "on" || !!cfg?.auto);
  const [, setTick] = useState(0);
  useEffect(() => {
    if (!on) return;
    const fn = () => setTick((n) => n + 1);
    subscribers.add(fn);
    return () => void subscribers.delete(fn);
  }, [on]);
  useEffect(() => {
    if (on && cfg) loadChat(m.chatJid);
  }, [on, cfg?.lang, m.chatJid]);
  const found = on ? translations.get(`${m.chatJid}|${m.id}`) : undefined;
  if (!found) return null;
  const name = cfg?.languages[found.from];
  return (
    <div className="translation" lang={cfg?.lang}>
      <span className="translation__label">Traduzido · {name ?? (found.from ? found.from.toUpperCase() : "outro idioma")}</span>
      <p className="translation__text">
        <WaText text={found.text} />
      </p>
    </div>
  );
}
