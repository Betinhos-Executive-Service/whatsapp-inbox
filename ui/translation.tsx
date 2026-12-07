import { useEffect, useState } from "react";
import { api, type AppState, type Message } from "./api.ts";
import { WaText } from "./wa-format.tsx";

/** Tradução automática das recebidas, abaixo do balão. Cache do servidor; aqui só na sessão (inclui o "sem tradução"). */
const translations = new Map<string, { from: string; text: string } | null>();

type TranslateConfig = AppState["translate"];
let config: TranslateConfig | null = null;
const listeners = new Set<(c: TranslateConfig | null) => void>();
/** A raiz do app publica o idioma padrão e os nomes dos idiomas; o balão e o campo leem daqui. */
export const publishTranslateConfig = (c: TranslateConfig | undefined) => {
  config = c ?? null;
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
/** Mensagens curtas ou sem letras (emoji, link, número) nunca são traduzidas: nem consulta o servidor. */
const worthTranslating = (m: Message) => !m.fromMe && !m.deleted && !m.media && m.kind === "text" && (m.text.match(/\p{L}/gu)?.length ?? 0) >= MIN_LETTERS;

export function Translation({ m }: { m: Message }) {
  const enabled = worthTranslating(m);
  const cacheKey = `${m.chatJid}|${m.id}`;
  const [found, setFound] = useState(() => translations.get(cacheKey) ?? null);
  const cfg = useTranslateConfig();
  useEffect(() => {
    if (!enabled) return;
    let alive = true;
    if (!translations.has(cacheKey)) {
      api
        .cachedTranslation(m.chatJid, m.id)
        .then((t) => {
          translations.set(cacheKey, t);
          if (alive && t) setFound(t);
        })
        .catch(() => undefined);
    }
    const onTranslation = (e: Event) => {
      const d = (e as CustomEvent<{ chatJid: string; id: string; from: string; text: string }>).detail;
      if (d.chatJid !== m.chatJid || d.id !== m.id) return;
      const t = { from: d.from, text: d.text };
      translations.set(cacheKey, t);
      setFound(t);
    };
    window.addEventListener("inbox:translation", onTranslation);
    return () => {
      alive = false;
      window.removeEventListener("inbox:translation", onTranslation);
    };
  }, [enabled, cacheKey, m.chatJid, m.id]);
  if (!enabled || !found) return null;
  const name = cfg?.languages[found.from];
  return (
    <div className="translation" lang={cfg?.lang}>
      <span className="translation__label">Traduzido de: {name ?? found.from}</span>
      <p className="translation__text">
        <WaText text={found.text} />
      </p>
    </div>
  );
}
