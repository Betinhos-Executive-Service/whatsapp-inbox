import { exitAttrs, useClosing, useReturnFocus } from "./exit.tsx";
import { AlarmClock, Check, LoaderCircle, StickyNote, Trash2, WandSparkles, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api, type Chat, type Reminder, type Summary } from "./api.ts";
import { aiName, isAiReady, useAiStatus, useUsdBrl } from "./ai-state.ts";
import { ResizeHandle } from "./resize.tsx";
import { Button, Input, Textarea } from "./ds/index.ts";
import { dayLabel, formatBrl, formatTime, formatTokens, formatUsd } from "./format.ts";

const pad = (n: number) => String(n).padStart(2, "0");
/** Valor de <Input type="datetime-local"> no horário deste computador. */
const toLocalInput = (ms: number) => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
};

function presets(now = new Date()): { label: string; at: number }[] {
  const at = (days: number, h: number, m = 0) => {
    const d = new Date(now);
    d.setDate(d.getDate() + days);
    d.setHours(h, m, 0, 0);
    return d.getTime();
  };
  const list = [{ label: "Em 1 hora", at: now.getTime() + 3600_000 }];
  if (now.getHours() < 17) list.push({ label: "Hoje 18:00", at: at(0, 18) });
  list.push({ label: "Amanhã 9:00", at: at(1, 9) });
  return list;
}

export const reminderLabel = (ms: number) => `${dayLabel(ms)} ${formatTime(ms)}`;

/** Painel lateral da conversa: nota interna (salva sozinha) e lembretes. */
export function NotesPanel({ chat, onChat, onClose, notify }: {
  chat: Chat;
  onChat: (c: Chat) => void;
  onClose: () => void;
  notify: (kind: "error" | "success", text: string) => void;
}) {
  const closing = useClosing();
  const panel = useRef<HTMLElement>(null);
  useReturnFocus(panel, closing);
  const [note, setNote] = useState(chat.note ?? "");
  const [saveState, setSaveState] = useState<"idle" | "saving" | "saved" | "error">("idle");
  const [reminders, setReminders] = useState<Reminder[] | null>(null);
  const [when, setWhen] = useState(() => toLocalInput(Date.now() + 3600_000));
  const [text, setText] = useState("");
  const [adding, setAdding] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const ai = useAiStatus();
  const usdBrl = useUsdBrl();
  const [summary, setSummary] = useState<Summary | null>(null);
  const [summarizing, setSummarizing] = useState(false);
  useEffect(() => setSummary(null), [chat.jid]);
  const summarize = async () => {
    setSummarizing(true);
    try {
      setSummary(await api.summary(chat.jid));
    } catch (e) {
      notify("error", `A ${aiName(ai)} não resumiu. ${(e as Error).message}`);
    } finally {
      setSummarizing(false);
    }
  };
  const lastSaved = useRef(chat.note ?? "");

  // Troca de conversa: recarrega tudo.
  useEffect(() => {
    setNote(chat.note ?? "");
    lastSaved.current = chat.note ?? "";
    setSaveState("idle");
    setReminders(null);
    api.reminders(chat.jid).then(setReminders).catch((e) => notify("error", e.message));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chat.jid]);

  // Lembrete concluído/vencido em outro lugar muda reminderAt: recarrega a lista.
  useEffect(() => {
    api.reminders(chat.jid).then(setReminders).catch(() => undefined);
  }, [chat.jid, chat.reminderAt]);

  const unsaved = useRef<{ jid: string; note: string } | null>(null);
  const saveNote = async (value: string) => {
    clearTimeout(timer.current);
    unsaved.current = null;
    if (value === lastSaved.current) return;
    setSaveState("saving");
    try {
      onChat(await api.update(chat.jid, { note: value }));
      lastSaved.current = value;
      setSaveState("saved");
    } catch (e) {
      setSaveState("error");
      notify("error", `Nota não salva. ${(e as Error).message}`);
    }
  };

  // Salva 800 ms depois da última tecla, e ao sair do campo ou fechar o painel.
  // O bloqueio do app desmonta o painel com o cursor no campo, sem `blur`: o que faltava salvar sai aqui.
  useEffect(
    () => () => {
      clearTimeout(timer.current);
      const last = unsaved.current;
      if (last) void api.update(last.jid, { note: last.note }).catch(() => undefined);
    },
    [],
  );
  const onNoteChange = (value: string) => {
    setNote(value);
    setSaveState("idle");
    clearTimeout(timer.current);
    unsaved.current = { jid: chat.jid, note: value };
    timer.current = setTimeout(() => void saveNote(value), 800);
  };

  const add = async (dueAt: number) => {
    if (!Number.isFinite(dueAt) || dueAt <= Date.now()) {
      notify("error", "Escolha uma data e hora no futuro para o lembrete.");
      return;
    }
    setAdding(true);
    try {
      await api.addReminder(chat.jid, dueAt, text);
      setText("");
      setReminders(await api.reminders(chat.jid));
      notify("success", `Lembrete criado para ${reminderLabel(dueAt)}.`);
    } catch (e) {
      notify("error", (e as Error).message);
    } finally {
      setAdding(false);
    }
  };

  const finish = async (r: Reminder, mode: "done" | "delete") => {
    try {
      onChat(mode === "done" ? await api.doneReminder(r.id) : await api.deleteReminder(r.id));
      setReminders((list) => list?.filter((x) => x.id !== r.id) ?? null);
    } catch (e) {
      notify("error", (e as Error).message);
    }
  };

  return (
    <aside ref={panel} className="notes" aria-label="Notas e lembretes" {...exitAttrs(closing)}>
      <ResizeHandle cssVar="--inbox-side-w" storageKey="inbox:side-w" initial={320} min={280} max={560} edge="start" reserve={360} label="Largura do painel lateral" />
      <header className="notes__header">
        <h3 className="heading-card notes__heading">
          <StickyNote size={18} aria-hidden /> Notas e lembretes
        </h3>
        <Button
          variant="ghost"
          size="compact"
          icon={<X size={16} aria-hidden />}
          aria-label="Fechar notas e lembretes"
          onClick={() => {
            void saveNote(note);
            onClose();
          }}
        />
      </header>
      <div className="notes__body">
        <section className="notes__section" aria-labelledby="notes-note">
          <div className="notes__section-head">
            <h4 id="notes-note" className="notes__title">
              <StickyNote size={15} aria-hidden /> Nota interna
            </h4>
            <span
              className={`notes__status${saveState === "saved" ? " is-saved" : saveState === "error" ? " is-error" : ""}`}
              role="status"
              title={saveState === "error" ? "Saia do campo para tentar de novo." : undefined}
            >
              {saveState === "saving"
                ? "Salvando…"
                : saveState === "saved"
                  ? <><Check size={13} aria-hidden /> Salva</>
                  : saveState === "error"
                    ? "Não salva"
                    : "Salva sozinha"}
            </span>
          </div>
          <textarea
            className="notes__note"
            rows={5}
            maxLength={5000}
            value={note}
            aria-labelledby="notes-note"
            placeholder="Só você vê. Ex.: prefere áudio, empresa X, motorista preferido…"
            onChange={(e) => onNoteChange(e.target.value)}
            onBlur={() => void saveNote(note)}
          />
        </section>

        <section className="notes__section" aria-labelledby="notes-reminders">
          <div className="notes__section-head">
            <h4 id="notes-reminders" className="notes__title">
              <AlarmClock size={15} aria-hidden /> Lembretes
            </h4>
            {!!reminders?.length && <span className="badge">{reminders.length}</span>}
          </div>
          {reminders === null ? (
            <p className="hint" aria-busy="true">
              Carregando lembretes…
            </p>
          ) : reminders.length === 0 ? (
            <p className="hint">Nenhum lembrete. Quando vencer, a conversa volta para Abertas e o app avisa.</p>
          ) : (
            <ul className="reminders">
              {[...reminders].sort((a, b) => a.dueAt - b.dueAt).map((r) => {
                const due = r.dueAt <= Date.now();
                return (
                  <li key={r.id} className={`reminder${due ? " reminder--due" : ""}`}>
                    <AlarmClock size={16} aria-hidden />
                    <span className="reminder__text">
                      <span className="reminder__when">
                        <strong>{reminderLabel(r.dueAt)}</strong>
                        {due && <span className="badge badge--warning">Vencido</span>}
                      </span>
                      {r.text && <span className="reminder__note">{r.text}</span>}
                    </span>
                    <button className="icon-button icon-button--plain" title="Concluir" aria-label={`Concluir lembrete de ${reminderLabel(r.dueAt)}`} onClick={() => void finish(r, "done")}>
                      <Check size={16} aria-hidden />
                    </button>
                    <button className="icon-button icon-button--plain" title="Apagar" aria-label={`Apagar lembrete de ${reminderLabel(r.dueAt)}`} onClick={() => void finish(r, "delete")}>
                      <Trash2 size={16} aria-hidden />
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
          <div className="notes__new" role="group" aria-label="Novo lembrete">
            <span className="field__label">Novo lembrete</span>
            <label className="field">
              <span className="sr-only">Texto do lembrete</span>
              <input value={text} maxLength={300} placeholder="Sobre o quê? (opcional)" onChange={(e) => setText(e.target.value)} />
            </label>
            <div className="notes__presets">
              {presets().map((p) => (
                <button key={p.label} className="button button--secondary button--compact" disabled={adding} onClick={() => void add(p.at)}>
                  {p.label}
                </button>
              ))}
            </div>
            <div className="notes__custom">
              <label className="field">
                <span className="sr-only">Data e hora do lembrete</span>
                <input type="datetime-local" value={when} onChange={(e) => setWhen(e.target.value)} />
              </label>
              <button className="button button--primary button--compact" disabled={adding || !when} aria-busy={adding || undefined} onClick={() => void add(new Date(when).getTime())}>
                {adding ? <LoaderCircle className="spin" size={16} aria-hidden /> : <AlarmClock size={16} aria-hidden />}
                Lembrar
              </button>
            </div>
          </div>
        </section>

        <section className="notes__section notes__section--ai" aria-labelledby="notes-ai">
          <div className="notes__section-head">
            <h4 id="notes-ai" className="notes__title">
              <WandSparkles size={15} aria-hidden /> Resumo ({aiName(ai)})
            </h4>
          </div>
          {summary ? (
            <dl className="summary">
              <dt>Resumo</dt>
              <dd>{summary.resumo}</dd>
              {summary.pedido && (
                <>
                  <dt>O que quer</dt>
                  <dd>{summary.pedido}</dd>
                </>
              )}
              {summary.proximoPasso && (
                <>
                  <dt>Próximo passo</dt>
                  <dd>{summary.proximoPasso}</dd>
                </>
              )}
            </dl>
          ) : (
            <p className="hint">{isAiReady(ai) ? (ai?.provider === "deepseek" ? "Gera um resumo das últimas mensagens com a DeepSeek." : ai?.provider === "claude" ? "Gera um resumo com o Claude do seu plano. Pode levar mais de um minuto." : "Gera um resumo das últimas mensagens.") : "Ative a IA em Configurações › IA para usar."}</p>
          )}
          {(isAiReady(ai) || summary) && <div className="cluster">
            <Button variant="secondary" size="compact" disabled={!isAiReady(ai)} loading={summarizing} icon={<WandSparkles size={16} aria-hidden />} onClick={() => void summarize()}>
              {summary ? "Resumir de novo" : "Resumir conversa"}
            </Button>
          </div>}
          {(isAiReady(ai) || chat.aiUsage.calls > 0) && <p className="hint notes__usage">
            {chat.aiUsage.calls === 0
              ? "Nenhuma chamada de IA nesta conversa ainda."
              : `IA nesta conversa: ${chat.aiUsage.calls} chamada${chat.aiUsage.calls > 1 ? "s" : ""} · ${formatTokens(chat.aiUsage.tokens)} tokens · ${formatBrl(chat.aiUsage.costUsd * usdBrl)} (${formatUsd(chat.aiUsage.costUsd)})`}
          </p>}
        </section>
      </div>
    </aside>
  );
}
