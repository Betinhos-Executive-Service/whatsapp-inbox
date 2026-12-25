import { useEffect, useState } from "react";
import { detectLanguage, MIN_LETTERS, translatableText } from "../server/lang.ts";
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

export function forgetTranslations(jid: string) {
  loadedChats.delete(jid);
  for (const key of translations.keys()) if (key.startsWith(`${jid}|`)) translations.delete(key);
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

/** Mensagens curtas ou sem letras (emoji, link, número) nunca são traduzidas. */
const worthTranslating = (m: Message) => (translatableText(m).match(/\p{L}/gu)?.length ?? 0) >= MIN_LETTERS;
/** Pedidas pelo botão ou pelo menu nesta sessão: aparecem mesmo com a tradução automática desligada. */
const requested = new Set<string>();
/** Pedida e a IA disse que já estava no idioma padrão. */
const notNeeded = new Set<string>();
/** Pedidos em andamento e os que falharam (mensagem do erro). */
const busy = new Set<string>();
const failed = new Map<string, string>();
/** Recebida há pouco com a automática ligada: a tradução ainda pode estar a caminho, sem botão. */
const PENDING_MS = 60_000;

/** Menu da mensagem: oferece "Traduzir" para qualquer recebida de texto ainda sem tradução à vista, sem depender da detecção local. */
export function canTranslateNow(m: Message): boolean {
  const key = `${m.chatJid}|${m.id}`;
  return !!config && worthTranslating(m) && !busy.has(key) && !(requested.has(key) && translations.has(key));
}

/** Pede a tradução ao servidor; o balão mostra o andamento e o resultado. */
export async function translateNow(m: Message): Promise<void> {
  const key = `${m.chatJid}|${m.id}`;
  if (busy.has(key)) return;
  busy.add(key);
  failed.delete(key);
  notNeeded.delete(key);
  requested.add(key);
  notify();
  try {
    const r = await api.translateMessage(m.chatJid, m.id);
    if (r.text) translations.set(key, r);
    else notNeeded.add(key);
  } catch (e) {
    failed.set(key, e instanceof Error ? e.message : String(e));
  } finally {
    busy.delete(key);
    notify();
  }
}

/** `auto`: exceção da conversa (`chat.autoTranslate`); null segue a opção geral. */
export function Translation({ m, auto }: { m: Message; auto: "on" | "off" | null }) {
  const cfg = useTranslateConfig();
  const eligible = !!cfg && worthTranslating(m);
  const autoOn = auto !== "off" && (auto === "on" || !!cfg?.auto);
  const key = `${m.chatJid}|${m.id}`;
  const [, setTick] = useState(0);
  useEffect(() => {
    if (!eligible) return;
    const fn = () => setTick((n) => n + 1);
    subscribers.add(fn);
    return () => void subscribers.delete(fn);
  }, [eligible]);
  useEffect(() => {
    if (eligible) loadChat(m.chatJid);
  }, [eligible, cfg?.lang, m.chatJid]);
  if (!eligible || !cfg) return null;
  const found = translations.get(key);
  const asked = requested.has(key);
  if (found && (autoOn || asked)) {
    const name = cfg.languages[found.from];
    return (
      <div className="translation" lang={cfg.lang}>
        <span className="translation__label">Traduzido · {name ?? (found.from ? found.from.toUpperCase() : "outro idioma")}</span>
        <p className="translation__text">
          <WaText text={found.text} />
        </p>
      </div>
    );
  }
  const target = cfg.languages[cfg.lang] ?? cfg.lang;
  // Pedida pelo menu mesmo sem detecção: mostra o retorno ali no balão.
  if (asked && notNeeded.has(key)) return <span className="translation__label">Já está em {target}</span>;
  // Botão sob demanda: recebida em outro idioma (pela mesma detecção do servidor) que ainda não tem tradução.
  const detected = detectLanguage(translatableText(m));
  const error = failed.get(key);
  const working = busy.has(key);
  if (!asked && (!detected || detected === cfg.lang || notNeeded.has(key) || (autoOn && !found && Date.now() - m.at < PENDING_MS))) return null;
  const name = detected && detected !== cfg.lang ? (cfg.languages[detected] ?? detected.toUpperCase()) : null;
  return (
    <button type="button" className={`translation__action${error ? " translation__action--error" : ""}`} disabled={working} title={error ?? `Traduzir ${name ? `do ${name} ` : ""}para ${target}`} onClick={() => void translateNow(m)}>
      {working ? "Traduzindo…" : error ? "Não traduziu · tentar de novo" : name ? `Traduzir · ${name}` : "Traduzir"}
    </button>
  );
}
