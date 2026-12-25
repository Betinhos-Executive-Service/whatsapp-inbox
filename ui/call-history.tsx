// Ligações: histórico de todas as conversas num painel sobre a lista. Some se o servidor não tem a rota.
import { ArrowLeft, LoaderCircle, Phone, PhoneIncoming, PhoneMissed, PhoneOutgoing, Video } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { Alert, Button, SegmentedControl } from "./ds/index.ts";
import { api, type Message } from "./api.ts";
import { Avatar } from "./avatar.tsx";
import { useCallAccess } from "./call.tsx";
import { callSummary, mergeCalls, type CallHistoryItem, type CallHistoryPage } from "./call-history-state.ts";
import { exitAttrs, useReturnFocus } from "./exit.tsx";
import { listTime } from "./format.ts";
import { useExit } from "./motion.ts";

/** O servidor tem o histórico? (404 no Node/Electron). */
export function useHasCallHistory(): boolean {
  const [has, setHas] = useState(false);
  useEffect(() => {
    api.callHistory().then((p) => setHas(Array.isArray(p?.items))).catch(() => undefined);
  }, []);
  return has;
}

function Row({ item, onOpen }: { item: CallHistoryItem; onOpen: (jid: string, id: string) => void }) {
  const { canCall, inCall, start } = useCallAccess(item.chatJid);
  const Icon = item.video ? Video : item.missed ? PhoneMissed : item.direction === "out" ? PhoneOutgoing : PhoneIncoming;
  return (
    <li className="call-history__item">
      <button type="button" className="contacts-panel__row" onClick={() => onOpen(item.chatJid, item.id)}>
        <Avatar jid={item.chatJid} name={item.name} className="avatar--sm" />
        <span className="contacts-panel__text">
          <span className="contacts-panel__name">{item.name}</span>
          <span className={`call-history__meta${item.missed ? " call-history__meta--missed" : ""}`}>
            <Icon size={13} aria-hidden /> {callSummary(item)}
          </span>
        </span>
        <time className="call-history__when" dateTime={new Date(item.at).toISOString()}>{listTime(item.at)}</time>
      </button>
      {canCall && (
        <button
          type="button"
          className="call-icon-btn"
          aria-label={`Ligar para ${item.name}`}
          title={inCall ? "Já há uma chamada em andamento" : "Ligar (voz)"}
          disabled={inCall}
          onClick={start}
        >
          <Phone size={16} aria-hidden />
        </button>
      )}
    </li>
  );
}

export function CallHistoryPanel({ onClose, onOpenAt }: { onClose: () => void; onOpenAt: (jid: string, id: string) => void }) {
  const [missed, setMissed] = useState(false);
  const [page, setPage] = useState<CallHistoryPage | null>(null);
  const [loadingMore, setLoadingMore] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [closing, close] = useExit(onClose);
  const panel = useRef<HTMLElement>(null);
  useReturnFocus(panel, closing);
  // Resposta de um filtro antigo não entra na lista do novo.
  const generation = useRef(0);

  const load = useCallback(() => {
    const mine = ++generation.current;
    setPage(null);
    setError(null);
    setLoadingMore(false);
    api
      .callHistory(missed)
      .then((p) => mine === generation.current && setPage(p))
      .catch((e: Error) => mine === generation.current && setError(e.message));
  }, [missed]);
  useEffect(load, [load]);

  // Ligação nova (ou que mudou de "tocando" para perdida) entra sem recarregar o que já foi paginado.
  useEffect(() => {
    const refresh = () => {
      const mine = generation.current;
      api
        .callHistory(missed)
        .then((p) => mine === generation.current && setPage((now) => now && { ...now, items: mergeCalls(now.items, p.items) }))
        .catch(() => undefined);
    };
    // Apagada (para todos ou só para mim): o `mergeCalls` não tira, então sai aqui.
    const drop = ({ chatJid, id }: { chatJid: string; id: string }) =>
      setPage((now) => now && { ...now, items: now.items.filter((c) => c.chatJid !== chatJid || c.id !== id) });
    const onMessage = (e: Event) => {
      const m = (e as CustomEvent<Message>).detail;
      if (m.kind !== "call") return;
      if (m.deleted) drop(m);
      else refresh();
    };
    const onRemove = (e: Event) => drop((e as CustomEvent<{ chatJid: string; id: string }>).detail);
    window.addEventListener("inbox:message", onMessage);
    window.addEventListener("inbox:update", onMessage);
    window.addEventListener("inbox:remove", onRemove);
    // Histórico sincronizado e reconexão não mandam uma mensagem por ligação.
    window.addEventListener("inbox:resync", refresh);
    return () => {
      window.removeEventListener("inbox:message", onMessage);
      window.removeEventListener("inbox:update", onMessage);
      window.removeEventListener("inbox:remove", onRemove);
      window.removeEventListener("inbox:resync", refresh);
    };
  }, [missed]);

  const more = () => {
    if (!page?.next) return;
    const mine = generation.current;
    setLoadingMore(true);
    setError(null);
    api
      .callHistory(missed, page.next)
      .then((p) => mine === generation.current && setPage((now) => now && { items: mergeCalls(p.items, now.items), next: p.next }))
      .catch((e: Error) => mine === generation.current && setError(e.message))
      .finally(() => mine === generation.current && setLoadingMore(false));
  };

  useEffect(() => {
    requestAnimationFrame(() => panel.current?.querySelector<HTMLButtonElement>("button")?.focus({ preventScroll: true }));
  }, []);

  return (
    <div className="contacts-slot">
      <aside
        ref={panel}
        className="contacts-panel"
        {...exitAttrs(closing)}
        aria-label="Ligações"
        // Esc só com o foco aqui: a conversa aberta ao lado usa a mesma tecla.
        onKeyDown={(e) => {
          if (e.key === "Escape" && !e.defaultPrevented) {
            e.preventDefault();
            close();
          }
        }}
      >
        <header className="contacts-panel__header">
          <Button variant="ghost" size="compact" icon={<ArrowLeft size={18} aria-hidden />} aria-label="Voltar para as conversas" onClick={close} />
          <h2 className="heading-card">Ligações</h2>
        </header>
        <div className="call-history__filter">
          <SegmentedControl
            aria-label="Filtrar ligações"
            fullWidth
            options={[{ value: "all", label: "Todas" }, { value: "missed", label: "Perdidas" }]}
            value={missed ? "missed" : "all"}
            onChange={(v) => setMissed(v === "missed")}
          />
        </div>
        <div className="contacts-panel__list">
          {error && (
            <Alert tone="danger" role="alert">
              Não foi possível carregar as ligações. {error}{" "}
              <Button variant="ghost" size="compact" onClick={page ? more : load}>
                Tentar de novo
              </Button>
            </Alert>
          )}
          {!page && !error && (
            <p className="hint contacts-panel__empty">
              <LoaderCircle className="spin" size={16} aria-hidden /> Carregando ligações…
            </p>
          )}
          {page?.items.length === 0 && <p className="hint contacts-panel__empty call-history__empty">{missed ? "Nenhuma ligação perdida." : "Nenhuma ligação ainda."}</p>}
          <ul className="contacts-panel__group">
            {page?.items.map((item) => <Row key={`${item.chatJid}/${item.id}`} item={item} onOpen={onOpenAt} />)}
          </ul>
          {page?.next && (
            <Button variant="ghost" fullWidth disabled={loadingMore} onClick={more}>
              Mostrar mais
            </Button>
          )}
        </div>
      </aside>
    </div>
  );
}
