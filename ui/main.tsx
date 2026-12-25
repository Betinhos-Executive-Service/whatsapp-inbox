import {
  AlarmClock,
  Archive,
  ArrowLeft,
  BellOff,
  LockKeyhole,
  Pin,
  Ban,
  Check,
  CheckCircle2,
  Forward,
  MoreVertical,
  Pencil,
  Reply,
  Trash2,
  CircleDot,
  Clock,
  Hourglass,
  Inbox,
  LoaderCircle,
  Mic,
  Paperclip,
  Contact,
  MessageSquareText,
  Search,
  SendHorizontal,
  Settings,
  UserPlus,
  Smartphone,
  Sparkles,
  WandSparkles,
  StickyNote,
  Zap,
  TriangleAlert,
  WifiOff,
  X,
  Clock3,
  Camera,
  ChevronUp,
  ChevronDown,
  ListChecks,
  MapPin,
  MessageCircle,
  MessageSquarePlus,
  Plus,
  Star,
  Sticker,
  Timer,
  UserRoundPlus,
  PencilLine,
  RefreshCw,
  Phone,
} from "lucide-react";
import { lazy, memo, Suspense, useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState, type DragEvent, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { priorityLevel, priorityScore } from "./priority.ts";
import { phoneDigits } from "./location.ts";
import { mediaUrl, photoUrl, api, type ApiError, type OutgoingMedia, type AppState, type Chat, type ChatPatch, type Connection, type LockedStatus, type Message, type Participant, type Presence, type QuickReply, type SearchHit, type Status, type Priority } from "./api.ts";
import { ChatItemMenu, drafts, isMuted, useDraft, isSnoozed, MessageHits, ShortcutsDialog, untilLabel } from "./organize.tsx";
import { Avatar, refreshAvatars } from "./avatar.tsx";
import { mergeChats } from "./chat-list.ts";
import { CALL_EVENT, CallAccessProvider, CallBar, CallButton, useCalls, VideoCallButton } from "./call.tsx";
import { useVideoPanel, VideoPanel } from "./call-video.tsx";
import { FloatingVideo } from "./call-float.tsx";
import { PhonePairing, usePairing, type PairingController } from "./pair.tsx";
import { CallHistoryPanel, useHasCallHistory } from "./call-history.tsx";
import { createSyncDone, createSyncEnd, syncBadge } from "./sync-badge.ts";
import { AiQuickPicker } from "./ai-quick.tsx";
import { Button, Menu, SearchBox, Select } from "./ds/index.ts";
import { LocationDialog, MessageInfoDialog, NewGroupDialog, PollDialog, StarredDialog, StickerDialog } from "./dialogs.tsx";
import { CameraDialog } from "./camera.tsx";
import { groupAlbums, outgoingAlbum } from "./album.ts";
import { toSticker } from "./sticker.ts";
import { isRich, PinnedBar, RichContent, type RichActions } from "./rich.tsx";
import {
  applyMentions,
  canRevoke,
  DeleteDialog,
  filterParticipants,
  insertMention,
  MentionMenu,
  mentionLabel,
  mentionQuery,
  messageBody,
  PendingDraftBar,
  quoteAuthor,
  ReplyBar,
  type MentionPick,
} from "./conversation.tsx";
import { ProfilePanel, type ProfileTarget } from "./profile.tsx";
import { applyAppearance, applyTheme, storedAppearance, storedTheme } from "./theme.ts";
import { NotesPanel, reminderLabel } from "./notes.tsx";
import { ResizeHandle } from "./resize.tsx";
import { ImageEditor } from "./image-editor/ImageEditor.tsx";
import { canEditImage } from "./image-editor/model.ts";
import { dragAutoScroll, hasFiles, tray, useFileDrag, useSpringLoad, useTrayCount } from "./file-drag.ts";
import { AttachmentTray, canCopyFiles, canViewOnce, clock, copyMedia, copyMediaFiles, fileToOutgoing, forgetAudio, MAX_ATTACHMENT, MediaView, PhotoViewer, RecordingBar, snapshotFile, toAttachment, useRecorder, viewMedia, warmCopy, type Attachment, AlbumView } from "./media.tsx";
import { aiName, isAiReady, publishAi, useAiStatus, useUsdBrl } from "./ai-state.ts";
import { fillQuickReply, quickQuery, QuickReplyMenu } from "./quick.tsx";
import { convertEmoticon, EmojiButton, EmojiShortcutMenu, emojiQuery, insertAt, insertEmojiShortcut, rememberEmoji, searchEmoji, undoEmoticon, useEmojiData, type EmoticonSwap } from "./emoji.tsx";
import type { Emoji } from "./emoji-data.ts";
import { dayLabel, formatBrl, formatBuild, formatTime, formatTokens, initials, lastSeenLabel, listTime, normalize, percent, sameDay } from "./format.ts";
// Configurações só carregam na primeira abertura: menos JS para interpretar ao iniciar.
const SettingsDrawer = lazy(() => import("./settings.tsx").then((m) => ({ default: m.SettingsDrawer })));
import { UpdateDialog } from "./update.tsx";
import { ForwardDialog } from "./forward.tsx";
import { exitAttrs, Exit, useClosing } from "./exit.tsx";
import { MessageMenu, type MenuAt } from "./message-menu.tsx";
import { animate, BUBBLE_IN, flipMoves, freshTail, MOTION, motionOff, toastPoses, OPEN_IN, openingCascade, openingGate, POP_IN, SPIN_BACK, SPIN_IN, STATUS_IN, SWAP_IN, TICK_IN, transformNow, useLinger, useLingerList, usePulse, centerOf, type Point } from "./motion.ts";
import { RollingCount } from "./rolling-count.tsx";
import { TabIndicator } from "./tab-indicator.tsx";
import { AckIcon, canEdit, CopyButton, EditBar, ReactButton, ReactionList } from "./message-extras.tsx";
import { WaInline, WaLive, WaText } from "./wa-format.tsx";
import { firstLink, toggleWa } from "./wa-text.ts";
import { LinkCard } from "./link-preview.tsx";
import { canTranslateNow, forgetTranslations, publishTranslateConfig, Translation, translateNow, useTranslateConfig } from "./translation.tsx";
import { forgetContact } from "./contact-list.ts";
import { forgetCrisp } from "./crisp-image.ts";
import { ChatPeek, forgetPreview, PEEK_DELAY } from "./hover-preview.tsx";
import { ContactCards, ContactForm, ContactPicker, ContactsPanel, type ContactTarget } from "./contacts.tsx";
import { SelectionBar } from "./selection.tsx";
import { selectionText } from "./selection-text.ts";
import { desktop, useAccount } from "./desktop.ts";
import { LockGate, useLock } from "./lock.tsx";
import { LockedCodeDialog, LockedFolder } from "./locked.tsx";
import { isLockShortcut, LOCK_EVENT, resume } from "./lock-state.ts";
import { BADGE_FONT, badgeImage } from "./badge.ts";
import "./ds/styles.css";
import "./app.css";
import "./styles/minimal.css";
import "./styles/glass.css";
import "./styles/motion.css";

declare const __APP_VERSION__: string;
declare const __BUILD_DATE__: string;

// O index.html já pintou o tema salvo; aqui passa a acompanhar o Windows quando for "Sistema".
applyTheme(storedTheme());
applyAppearance(storedAppearance());

/** Arquivos soltos sobre uma conversa da lista; `seq` distingue dois soltos seguidos na mesma. */
type IncomingFiles = { jid: string; files: File[]; seq: number };
/** Resposta em particular: a mensagem do grupo vai citada na conversa individual `to`. */
type PrivateReply = { to: string; message: Message; from: { jid: string; name: string; isGroup: boolean } };

/** Prazo das temporárias em palavras (mesma regra do servidor). */
const ephemeralLabel = (s: number) => (s % 86400 === 0 ? (s === 86400 ? "24 horas" : `${s / 86400} dias`) : `${Math.round(s / 3600)} horas`);

type Tab = Status | "todas";
const TABS: { id: Tab; label: string; icon: ReactNode }[] = [
  { id: "aberta", label: "Abertas", icon: <CircleDot size={16} aria-hidden /> },
  { id: "aguardando", label: "Aguardando", icon: <Clock size={16} aria-hidden /> },
  { id: "resolvida", label: "Resolvidas", icon: <CheckCircle2 size={16} aria-hidden /> },
  { id: "todas", label: "Todas", icon: <Inbox size={16} aria-hidden /> },
];
/** Conteúdo de uma aba de status; repetido na camada recortada do destaque (ui/tab-indicator.tsx). */
const statusTab = (t: (typeof TABS)[number], count: number) => (
  <>
    <span className="segmented__icon">{t.icon}</span>
    <span className="segmented__label">{t.label}</span> <span className="segmented__count">{count}</span>
  </>
);
const STATUS_META: Record<Status, { label: string; icon: ReactNode }> = {
  aberta: { label: "Aberta", icon: <CircleDot size={16} aria-hidden /> },
  aguardando: { label: "Aguardando", icon: <Clock size={16} aria-hidden /> },
  resolvida: { label: "Resolvida", icon: <CheckCircle2 size={16} aria-hidden /> },
};
/** Ícones sem círculo próprio: o ativo ganha um círculo cheio na cor do status. */
const STATUS_ICON_SM: Record<Status, ReactNode> = {
  aberta: <MessageCircle size={13} strokeWidth={2.5} aria-hidden />,
  aguardando: <Hourglass size={13} strokeWidth={2.5} aria-hidden />,
  resolvida: <Check size={14} strokeWidth={3} aria-hidden />,
};
const PAGE = 200;
/** Quanto a conversa espera o celular mandar as mensagens anteriores pedidas. */
const PHONE_HISTORY_WAIT = 30_000;

type Toast = { id: number; kind: "error" | "success"; text: string; action?: { label: string; run: () => void }; ttl?: number };

function useToasts() {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const last = useRef(0);
  const push = useCallback((kind: Toast["kind"], text: string, action?: Toast["action"]) => {
    const id = ++last.current;
    // Sucesso some sozinho; com "Desfazer", fica um pouco mais para dar tempo de clicar. Erro fica até fechar.
    const ttl = kind === "success" ? (action ? 8000 : 4000) : undefined;
    setToasts((t) => [...t.slice(-2), { id, kind, text, action, ttl }]);
    return id;
  }, []);
  const dismiss = useCallback((id: number) => setToasts((t) => t.filter((x) => x.id !== id)), []);
  const clear = useCallback(() => setToasts([]), []);
  return { toasts, push, dismiss, clear };
}

/** Grava a pose de cada aviso (variáveis que o CSS lê); quem está saindo fica com a última. */
function layoutToasts(box: HTMLElement, open: boolean) {
  const toasts = [...box.querySelectorAll<HTMLElement>(":scope > .toast:not([data-closing])")];
  // Altura pelo conteúdo: o aviso de trás está com a altura presa à do da frente.
  const heights = toasts.map((el) => {
    const cs = getComputedStyle(el);
    const content = Math.max(...[...el.children].map((c) => (c as HTMLElement).offsetHeight || c.getBoundingClientRect().height));
    const edges = parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom) + parseFloat(cs.borderTopWidth) + parseFloat(cs.borderBottomWidth);
    return Math.max(parseFloat(cs.minHeight) || 0, content + edges);
  });
  const front = heights[0];
  if (front === undefined) return;
  const poses = toastPoses(heights, open, parseFloat(getComputedStyle(box).rowGap) || 0);
  // Fechada, a pilha ocupa a altura do da frente; aberta, a da lista inteira.
  box.style.setProperty("--toast-height", `${open ? poses.at(-1)!.y + heights.at(-1)! : front}px`);
  poses.forEach((pose, level) => {
    const el = toasts[level]!;
    el.style.setProperty("--toast-y", `${pose.y}px`);
    el.style.setProperty("--toast-scale", String(pose.scale));
    el.style.setProperty("--toast-alpha", String(pose.opacity));
    el.style.setProperty("--toast-z", String(2 * (toasts.length - level)));
    el.style.height = !open && level ? `${front}px` : "";
  });
}

/** Pilha de avisos: o mais novo na frente, os outros atrás. Mouse em cima ou foco de teclado dentro abre
 * em lista e para o tempo dos que somem sozinhos. */
function Toasts({ toasts, dismiss }: { toasts: Toast[]; dismiss: (id: number) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [hover, setHover] = useState(false);
  const [focus, setFocus] = useState(false);
  // Toque (sem hover) num aviso de trás: fica aberta até tocar fora.
  const [pinned, setPinned] = useState(false);
  const open = hover || focus || pinned;

  // Quem sai continua no mesmo elemento até a saída terminar.
  const rows = [...useLingerList(toasts)].sort((a, b) => b.item.id - a.item.id);

  // O tempo de quem some sozinho só corre com a pilha fechada.
  const left = useRef(new Map<number, number>());
  useEffect(() => {
    if (open) return;
    const start = Date.now();
    const timed = toasts.filter((t) => t.ttl);
    const running = timed.map((t) => window.setTimeout(() => dismiss(t.id), left.current.get(t.id) ?? t.ttl));
    return () => {
      running.forEach((x) => window.clearTimeout(x));
      const spent = Date.now() - start;
      for (const t of timed) left.current.set(t.id, (left.current.get(t.id) ?? t.ttl!) - spent);
    };
  }, [toasts, open, dismiss]);

  // O aviso com o foco saiu (ou a pilha esvaziou): o navegador não avisa, então solta aqui.
  useEffect(() => {
    if (!document.activeElement?.closest(".toast:not([data-closing])")) setFocus(false);
    if (!toasts.length) {
      setHover(false);
      setPinned(false);
    }
  }, [toasts]);
  // Aviso que some debaixo do ponteiro não dispara a saída do mouse: confere no próximo movimento.
  useEffect(() => {
    if (!hover && !pinned) return;
    const outside = (e: Event) => !box.current?.contains(e.target as Node);
    const move = (e: PointerEvent) => outside(e) && setHover(false);
    const down = (e: PointerEvent) => outside(e) && setPinned(false);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerdown", down, true);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerdown", down, true);
    };
  }, [hover, pinned]);

  // Abrir e fechar a pilha é rápido (`fast`); aviso que chega ou sai reacomoda os outros com `move`.
  const flow = useRef({ open, toasts, fast: false });
  if (flow.current.open !== open) flow.current = { open, toasts, fast: true };
  else if (flow.current.toasts !== toasts) flow.current = { open, toasts, fast: false };
  const newest = useRef(0);
  newest.current = Math.max(newest.current, ...toasts.map((t) => t.id));

  useLayoutEffect(() => {
    if (box.current) layoutToasts(box.current, open);
  });
  // A largura muda com a janela e o texto quebra em outra altura.
  useEffect(() => {
    const el = box.current!;
    let width = el.offsetWidth; // só a largura: a altura quem grava é o próprio layout
    const observer = new ResizeObserver(() => {
      if (el.offsetWidth === width) return;
      width = el.offsetWidth;
      layoutToasts(el, open);
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [open]);

  let level = 0;
  return (
    <div
      ref={box}
      className="toasts"
      data-open={open || undefined}
      data-fast={flow.current.fast || undefined}
      onPointerEnter={(e) => e.pointerType === "mouse" && matchMedia("(hover: hover) and (pointer: fine)").matches && setHover(true)}
      onPointerLeave={() => setHover(false)}
      onFocus={(e) => e.target.matches(":focus-visible") && setFocus(true)}
      onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && setFocus(false)}
    >
      {rows.map(({ item: t, closing }) => {
        const behind = !closing && level++ > 0;
        const back = behind && !open;
        return (
          <div
            key={t.id}
            className={`toast toast--${t.kind}`}
            role={t.kind === "error" ? "alert" : "status"}
            data-new={t.id === newest.current || undefined}
            data-back={back || undefined}
            onClick={back ? () => setPinned(true) : undefined}
            {...exitAttrs(closing)}
          >
            {t.kind === "error" ? <TriangleAlert size={18} aria-hidden /> : <CheckCircle2 size={18} aria-hidden />}
            <span>{t.text}</span>
            {t.action && (
              <Button
                variant="ghost"
                size="compact"
                tabIndex={back ? -1 : undefined}
                onClick={() => {
                  dismiss(t.id);
                  t.action!.run();
                }}
              >
                {t.action.label}
              </Button>
            )}
            <Button variant="ghost" size="compact" tabIndex={back ? -1 : undefined} aria-label="Fechar aviso" icon={<X size={16} aria-hidden />} onClick={() => dismiss(t.id)} />
          </div>
        );
      })}
    </div>
  );
}

/** Id no formato do WhatsApp Web (3EB0 + 18 hex), gerado uma vez por mensagem para as novas tentativas reusarem. */
function newMessageId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(9));
  return `3EB0${Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("").toUpperCase()}`;
}

/** Contagem do "Tudo em dia" por 3 s depois que a fila offline termina; null no resto do tempo. */
function useSyncDone(connection: Connection): number | null {
  const [done, setDone] = useState<number | null>(null);
  const tracker = useRef<ReturnType<typeof createSyncDone> | null>(null);
  useEffect(() => {
    const t = createSyncDone(setDone);
    tracker.current = t;
    return () => t.dispose();
  }, []);
  useEffect(() => {
    tracker.current?.update(connection);
  }, [connection.status, connection.syncing, connection.received]);
  return done;
}

function ConnectionPill({ connection, online }: { connection: Connection; online: boolean }) {
  const syncDone = useSyncDone(connection);
  const sync = syncBadge(connection, syncDone);
  // O selo dá um toque quando o estado muda (o texto "Recebendo 12 mensagens" contando não conta).
  const pill = usePulse<HTMLSpanElement>(!online ? "off" : sync ? `sync-${sync.tone}` : connection.status, SWAP_IN, MOTION.fast);
  if (!online) {
    return (
      <span ref={pill} className="pill pill--danger">
        <WifiOff size={14} aria-hidden /> App desligado
      </span>
    );
  }
  const map: Record<Connection["status"], [string, string]> = {
    conectado: ["success", "Conectado"],
    qr: ["warning", "Aguardando QR"],
    iniciando: ["neutral", "Iniciando"],
    reconectando: ["warning", "Reconectando"],
    desconectado: ["danger", "Desconectado"],
  };
  if (sync) {
    return (
      <span ref={pill} className={`pill pill--${sync.tone}`} role="status" title={sync.title}>
        {sync.icon === "spin" ? <LoaderCircle className="spin" size={14} aria-hidden /> : <Check size={14} aria-hidden />} {sync.label}
      </span>
    );
  }
  const [tone, label] = map[connection.status];
  const busy = connection.status === "reconectando" || connection.status === "iniciando";
  return (
    <span ref={pill} className={`pill pill--${tone}`} role="status">
      {busy ? <LoaderCircle className="spin" size={14} aria-hidden /> : <span className="pill__dot" aria-hidden />} {label}
    </span>
  );
}

/**
 * Sem conexão (ou abrindo há mais de 15 s): o motivo em português e um botão para tentar já,
 * sem esperar a próxima tentativa automática.
 */
function ConnectionHelp({ connection, online, onReconnect }: { connection: Connection; online: boolean; onReconnect: () => void }) {
  const [slow, setSlow] = useState(false);
  const [asked, setAsked] = useState(false);
  const starting = connection.status === "iniciando";
  useEffect(() => {
    setSlow(false);
    if (!starting) return;
    const t = setTimeout(() => setSlow(true), 15_000);
    return () => clearTimeout(t);
  }, [starting]);
  useEffect(() => {
    if (!asked) return;
    const t = setTimeout(() => setAsked(false), 3_000);
    return () => clearTimeout(t);
  }, [asked]);
  const show = online && (connection.status === "reconectando" || connection.status === "desconectado" || (starting && slow));
  if (!show) return null;
  const text = connection.error ?? (starting ? "A conexão com o WhatsApp está demorando para abrir." : "Sem conexão com o WhatsApp.");
  return (
    <div className="connection-help" role="status">
      <p className="hint hint--warning">{text}</p>
      <Button
        variant="secondary"
        size="compact"
        icon={<RefreshCw size={14} aria-hidden />}
        disabled={asked}
        onClick={() => {
          setAsked(true);
          onReconnect();
        }}
      >
        Reconectar agora
      </Button>
    </div>
  );
}

function ConnectScreen({ connection, pairing, onSkip }: { connection: Connection; pairing: PairingController; onSkip: () => void }) {
  return (
    <div className="connect">
      <div className="surface connect__card">
        <div className="connect__icon">
          <Smartphone size={24} aria-hidden />
        </div>
        <h2 className="heading-detail">Conecte seu WhatsApp</h2>
        {pairing.step === "qr" ? (
          <>
            <ol className="connect__steps">
              <li>Abra o WhatsApp no celular.</li>
              <li>Toque em Mais opções ou Configurações e depois em Aparelhos conectados.</li>
              <li>Toque em Conectar aparelho e aponte a câmera para o código.</li>
            </ol>
            {connection.qr ? (
              <img className="connect__qr" src={connection.qr} alt="Código QR para conectar o WhatsApp" width={280} height={280} />
            ) : (
              <div className="connect__qr connect__qr--loading" aria-busy="true">
                <LoaderCircle className="spin" size={24} aria-hidden />
                <span>Gerando código…</span>
              </div>
            )}
            {connection.error && <p className="hint hint--warning">{connection.error}</p>}
            <p className="hint">O código muda a cada poucos segundos. Ele aparece aqui sozinho.</p>
            {pairing.supported && (
              <Button variant="secondary" onClick={pairing.open}>
                Conectar com número de telefone
              </Button>
            )}
          </>
        ) : (
          <>
            <PhonePairing pairing={pairing} />
            {connection.error && <p className="hint hint--warning">{connection.error}</p>}
          </>
        )}
        <Button variant="ghost" onClick={onSkip}>
          Ver conversas salvas
        </Button>
      </div>
    </div>
  );
}

/** Mesma conversa sem o palpite da IA; o cache mantém o objeto estável para o memo da lista. */
const noAiCache = new WeakMap<Chat, Chat>();
function withoutAi(chats: Map<string, Chat>): Map<string, Chat> {
  const out = new Map<string, Chat>();
  for (const [jid, c] of chats) {
    if (!c.ai && !c.aiError) {
      out.set(jid, c);
      continue;
    }
    let stripped = noAiCache.get(c);
    if (!stripped) noAiCache.set(c, (stripped = { ...c, ai: null, aiError: null }));
    out.set(jid, stripped);
  }
  return out;
}

/** Prioridade exibida: a da IA manda; sem ela, urgência e a nota local. Resolvida não tem cor. */
function displayPriority(chat: Chat): Priority | null {
  if (chat.status === "resolvida") return null;
  if (chat.ai?.priority) return chat.ai.priority;
  if ((chat.ai?.urgent ?? 0) >= 0.5) return "alta";
  return priorityLevel(priorityScore(chat));
}

const STATUS_TONE: Record<Status, string> = { aberta: "action", aguardando: "warning", resolvida: "success" };

/** Memo: chegada de mensagem numa conversa não redesenha as outras 200 da lista. */
const ChatItem = memo(function ChatItem({ chat, selected, onOpen, onMenu, onPeek, onPatch }: { chat: Chat; selected: boolean; onOpen: (jid: string) => void; onMenu: (jid: string, x: number, y: number, from?: Point) => void; onPeek: (jid: string | null, el?: HTMLElement) => void; onPatch: (jid: string, patch: ChatPatch) => void }) {
  const reminderDue = chat.reminderAt !== null && chat.reminderAt <= Date.now();
  // Prioridade só por cor: faixa à esquerda (vermelha = alta, âmbar = média, nenhuma = baixa).
  const priority = displayPriority(chat);
  const labels = [chat.label, ...chat.extraLabels].filter((l): l is string => !!l);
  const [photo, setPhoto] = useState(false);
  // Rascunho não enviado toma o lugar da prévia, como no WhatsApp; na conversa aberta ele já está no campo.
  const draft = useDraft(chat.jid).trim();
  const showDraft = !!draft && !selected;
  // Anexos deixados nesta conversa (ao trocar de conversa com a bandeja cheia).
  const pendingFiles = useTrayCount(chat.jid);
  // Não lidas: o número rola e o selo quica quando muda numa linha já montada (montar a linha não anima).
  const unreadText = chat.unread > 99 ? "99+" : chat.unread;
  const countEl = usePulse<HTMLSpanElement>(unreadText, [{ transform: "scale(.6)" }, { transform: "none" }], MOTION.detail);
  // O alfinete quica quando a conversa acaba de ser fixada.
  const pinEl = usePulse<SVGSVGElement>(!!chat.pinnedAt, POP_IN, MOTION.detail);
  return (
    <li className="chat-row" data-drop-jid={chat.jid}>
      <button
        className={`chat-item${priority && priority !== "baixa" ? ` chat-item--${priority}` : ""}`}
        aria-current={selected ? "true" : undefined}
        // Arrastando um arquivo, parar sobre a conversa abre ela (a aberta não precisa).
        data-spring={selected ? undefined : chat.jid}
        onClick={(e) => {
          onPeek(null);
          // Clique na foto (já carregada) amplia; no resto da linha, abre a conversa.
          if ((e.target as HTMLElement).matches(".avatar__img[data-loaded]")) setPhoto(true);
          else onOpen(chat.jid);
        }}
        onMouseEnter={(e) => onPeek(chat.jid, e.currentTarget)}
        onMouseLeave={() => onPeek(null)}
        onContextMenu={(e) => {
          e.preventDefault();
          onPeek(null);
          // Pelo teclado (tecla Menu / Shift+F10) não há ponto do mouse: abre sob o item e cresce dele.
          const box = e.currentTarget.getBoundingClientRect();
          const keyboard = e.clientX === 0 && e.clientY === 0;
          onMenu(chat.jid, keyboard ? box.left + 8 : e.clientX, keyboard ? box.bottom : e.clientY, keyboard ? (centerOf(e.currentTarget) ?? undefined) : undefined);
        }}
      >
        <Avatar jid={chat.jid} name={chat.name} />
        <span className="chat-item__body">
          <span className="chat-item__row">
            <span className="chat-item__name">{chat.name}</span>
            {priority && priority !== "baixa" ? (
              <span className={`chat-item__priority chat-item__priority--${priority}`} role="img" aria-label={`Prioridade ${PRIORITY_TEXT[priority]}`} title={`Prioridade ${PRIORITY_TEXT[priority]}`} />
            ) : (
              priority && <span className="sr-only">Prioridade {PRIORITY_TEXT[priority]}.</span>
            )}
            {isMuted(chat) && <BellOff className="chat-item__flag" size={14} aria-label="Silenciada" />}
            {chat.pinnedAt && <Pin ref={pinEl} className="chat-item__flag" size={14} aria-label="Fixada" />}
            <span className={`chat-item__time${chat.unread || chat.markedUnread ? " chat-item__time--unread" : ""}`}>{listTime(chat.lastAt)}</span>
          </span>
          <span className="chat-item__row">
            {showDraft ? (
              <span className="chat-item__preview chat-item__preview--draft" title={`Rascunho não enviado: ${draft}`}>
                <span className="chat-item__draft">
                  <PencilLine size={12} aria-hidden />
                  Rascunho:
                </span>{" "}
                {draft.replace(/\s+/g, " ")}
              </span>
            ) : (
              <span className="chat-item__preview">
                {chat.lastFromMe && <span className="chat-item__me">Você: </span>}
                {chat.lastText ? <WaInline text={chat.lastText} /> : "Sem mensagens"}
              </span>
            )}
            {chat.unread > 0 ? (
              <RollingCount ref={countEl} className="count" label={`${chat.unread} não lidas`} value={unreadText} />
            ) : (
              chat.markedUnread && <span className="count count--dot" role="img" aria-label="Marcada como não lida" />
            )}
          </span>
          {/* Linha discreta: etiquetas em texto e ícones; o espaço à direita é dos botões de status. */}
          <span className="chat-item__meta">
            {chat.pendingDraft && <Sparkles size={12} className="chat-item__meta-icon" aria-label="Resposta sugerida pela IA" />}
            {pendingFiles > 0 && !selected && (
              <span className="chat-item__files" title={`${pendingFiles} ${pendingFiles === 1 ? "anexo não enviado" : "anexos não enviados"}`}>
                <Paperclip size={12} aria-hidden />
                {pendingFiles}
                <span className="sr-only">{pendingFiles === 1 ? " anexo não enviado" : " anexos não enviados"}</span>
              </span>
            )}
            {chat.reminderAt !== null && (
              <AlarmClock
                size={12}
                className={`chat-item__meta-icon${reminderDue ? " chat-item__meta-icon--due" : ""}`}
                aria-label={reminderDue ? "Lembrete agora" : `Lembrete ${reminderLabel(chat.reminderAt)}`}
              />
            )}
            {isSnoozed(chat) && <Clock size={12} className="chat-item__meta-icon" aria-label={`Adiada até ${untilLabel(chat.snoozedUntil!)}`} />}
            {labels.length > 0 && <span className="chat-item__labels">{labels.join(" · ")}</span>}
          </span>
        </span>
      </button>
      <span className="chat-status" role="radiogroup" aria-label={`Status de ${chat.name}`}>
        {(Object.keys(STATUS_META) as Status[]).map((s) => (
          <button
            key={s}
            type="button"
            role="radio"
            aria-checked={chat.status === s}
            aria-label={STATUS_META[s].label}
            title={STATUS_META[s].label}
            className={`chat-status__item chat-status__item--${STATUS_TONE[s]}`}
            onClick={() => chat.status !== s && onPatch(chat.jid, { status: s })}
          >
            {STATUS_ICON_SM[s]}
          </button>
        ))}
      </span>
      {photo && <PhotoViewer src={photoUrl(chat.jid, true)} name={chat.name} onClose={() => setPhoto(false)} />}
    </li>
  );
});

/** Trechos com `query` (sem acento nem caixa) no texto das bolhas dentro de `root`. */
/**
 * Centraliza a mensagem rolando só a lista. `scrollIntoView` rola também os ancestrais com
 * overflow escondido (a moldura do app): a tela subia, sumia o cabeçalho e sobrava uma faixa
 * cinza embaixo até recarregar.
 */
function centerRow(list: HTMLElement, row: HTMLElement) {
  const top = list.scrollTop + row.getBoundingClientRect().top - list.getBoundingClientRect().top - (list.clientHeight - row.offsetHeight) / 2;
  list.scrollTo({ top, behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
}

function termRanges(root: HTMLElement, query: string): Range[] {
  const q = normalize(query);
  const ranges: Range[] = [];
  for (const p of root.querySelectorAll<HTMLElement>(".bubble__text")) {
    const walker = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode() as Text | null; node; node = walker.nextNode() as Text | null) {
      const raw = node.data;
      // Normaliza letra a letra para manter a posição no texto original.
      let flat = "";
      const pos: number[] = [];
      for (let i = 0; i < raw.length; i++) {
        const n = normalize(raw[i]);
        for (let k = 0; k < n.length; k++) pos.push(i);
        flat += n;
      }
      for (let at = flat.indexOf(q); at !== -1 && ranges.length < 500; at = flat.indexOf(q, at + q.length)) {
        const r = document.createRange();
        r.setStart(node, pos[at]);
        r.setEnd(node, pos[at + q.length - 1] + 1);
        ranges.push(r);
      }
    }
  }
  return ranges;
}

/** Busca que é só um número (dígitos, espaço, + ( ) . -): "pedido 12345678" ou um CPF no meio do texto não contam. */
const PHONE_LIKE = /^[\d\s()+.-]+$/;

/** Dígitos do número da conversa, para achar "(12) 3911-1007" em "+55 12 3911-1007". */
// Só número de pessoa: id de grupo e LID não são telefone e dariam acerto falso.
const chatDigits = (c: Chat) => (c.phone ?? (c.jid.endsWith("@s.whatsapp.net") ? c.jid.split("@")[0] : "")).replace(/\D/g, "");

/** Texto de busca já normalizado, uma vez por versão da conversa (objeto novo a cada mudança). */
const searchCache = new WeakMap<Chat, string>();
function searchText(c: Chat): string {
  let s = searchCache.get(c);
  if (s === undefined) searchCache.set(c, (s = normalize(`${c.name} ${c.phone ?? ""} ${c.lastText ?? ""} ${c.note ?? ""}`)));
  return s;
}

function ChatList(props: {
  chats: Chat[];
  byJid: Map<string, Chat>;
  labels: string[];
  selected: string | null;
  onOpen: (jid: string) => void;
  /** Abre a conversa já na mensagem achada pela busca (`query` abre a pesquisa da conversa com o termo). */
  onOpenAt: (jid: string, id: string, query?: string) => void;
  /** Mensagem aberta pela busca, para marcar o resultado na lista. */
  focusId: string | null;
  /** Ordem que está na tela, para os atalhos de próxima/anterior. */
  onVisible: (jids: string[]) => void;
  connection: Connection;
  useStatus: boolean;
  useLabels: boolean;
  usePriority: boolean;
  online: boolean;
  onSettings: () => void;
  loaded: boolean;
  /** Arquivar ou fixar pelo clique direito, sem abrir a conversa. */
  onPatch: (jid: string, patch: ChatPatch) => void;
  onNewChat: () => void;
  /** Número digitado na busca sem conversa: abre (ou cria) a conversa sem salvar contato. */
  onOpenPhone: (phone: string) => Promise<boolean>;
  onStarred: () => void;
  /** Ausente quando o servidor não tem o histórico de ligações. */
  onCalls?: () => void;
  /** Reconecta o WhatsApp e relê a lista: traz o que ficou para trás numa queda de internet. */
  onRefresh: () => void;
  /** Painel de contatos ("Nova conversa"), por cima da lista. */
  panel?: ReactNode;
  /** Trancar ou destrancar pelo menu; ausente = servidor sem o recurso. */
  onLock?: (chat: Chat) => void;
  /** Entrada "Trancadas" na lista; ausente = não aparece. */
  onLockedOpen?: () => void;
  /** Conversas da pasta Trancadas; null = fechada. */
  lockedChats: Chat[] | null;
  onLockedClose: () => void;
}) {
  const account = useAccount();
  const fileDrag = useFileDrag();
  const refreshing = props.connection.status === "reconectando" || (props.connection.status === "conectado" && !!props.connection.syncing);
  const canAttach = props.online && props.connection.status === "conectado";
  const [tabChoice, setTab] = useState<Tab>("todas");
  // Com status ou etiquetas desligados nas configurações, o filtro correspondente fica neutro.
  const tab: Tab = props.useStatus ? tabChoice : "todas";
  const [menu, setMenu] = useState<{ jid: string; x: number; y: number; from?: Point } | null>(null);
  const openMenu = useCallback((jid: string, x: number, y: number, from?: Point) => setMenu({ jid, x, y, from }), []);
  const closeMenu = useCallback(() => setMenu(null), []);
  const menuChat = menu ? props.byJid.get(menu.jid) : undefined;
  // Prévia ao parar o mouse num item: só com mouse de verdade, e nunca da conversa já aberta.
  const [peek, setPeek] = useState<{ jid: string; rect: DOMRect } | null>(null);
  const peekTimer = useRef(0);
  const onPeek = useCallback((jid: string | null, el?: HTMLElement) => {
    window.clearTimeout(peekTimer.current);
    setPeek(null);
    if (!jid || !el || !matchMedia("(hover: hover) and (pointer: fine)").matches) return;
    peekTimer.current = window.setTimeout(() => setPeek({ jid, rect: el.getBoundingClientRect() }), PEEK_DELAY);
  }, []);
  useEffect(() => () => window.clearTimeout(peekTimer.current), []);
  const peekChat = peek && peek.jid !== props.selected && !menu ? props.byJid.get(peek.jid) : undefined;
  const [showArchived, setShowArchived] = useState(false);
  const [onlyUnread, setOnlyUnread] = useState(false);
  // Como no WhatsApp: com o filtro ligado, a conversa que já apareceu como não lida continua
  // na lista depois de lida; só sai quando o filtro é desligado e ligado de novo.
  const keptUnread = useRef(new Set<string>());
  const toggleUnread = () => {
    keptUnread.current = new Set();
    setOnlyUnread((v) => !v);
  };
  const [labelChoice, setLabel] = useState("");
  const label = props.useLabels ? labelChoice : "";
  const [query, setQuery] = useState("");
  // A digitação responde na hora; o filtro de milhares de conversas vem logo depois.
  const deferredQuery = useDeferredValue(query);
  const [limit, setLimit] = useState(PAGE);
  // Deslize da lista (FLIP): a cada commit compara o topo de cada linha com o do anterior.
  const scroller = useRef<HTMLDivElement>(null);
  const rowTops = useRef(new Map<string, number>());
  const rowAnims = useRef(new Map<string, Animation>());
  const rowMode = useRef("");
  const wasLoaded = useRef(props.loaded);
  useLayoutEffect(() => {
    const box = scroller.current;
    const list = box?.querySelector<HTMLElement>("ul.chat-list:not([aria-busy])");
    const next = new Map<string, number>();
    const rows = new Map<string, HTMLElement>();
    list?.querySelectorAll<HTMLElement>(":scope > .chat-row").forEach((row) => {
      const key = row.dataset.dropJid;
      if (!key) return;
      // offsetTop ignora a transformação em curso; todas as linhas têm o mesmo ancestral.
      next.set(key, row.offsetParent === list ? row.offsetTop : row.offsetTop - list!.offsetTop);
      rows.set(key, row);
    });
    // Troca de aba, filtro, ordem, busca ou "mostrar mais" muda a lista de propósito: só guarda as posições.
    const mode = `${tab}|${showArchived}|${onlyUnread}|${label}|${order}|${deferredQuery}|${limit}`;
    const sameMode = rowMode.current === mode;
    rowMode.current = mode;
    const prev = rowTops.current;
    rowTops.current = next;
    if (!sameMode) rowAnims.current.forEach((a) => a.cancel());
    if (!sameMode || !box || !list || !prev.size || !next.size) return;
    const first = rows.values().next().value as HTMLElement;
    // Janela visível em coordenadas da lista (a lista em si nunca recebe transformação).
    const shown = box.getBoundingClientRect().top - list.getBoundingClientRect().top;
    const view = { top: shown, bottom: shown + box.clientHeight };
    for (const { key, dy } of flipMoves(prev, next, view, first.offsetHeight)) {
      const row = rows.get(key)!;
      const old = rowAnims.current.get(key);
      let carry = 0;
      if (old && old.playState === "running") carry = transformNow(row).m42;
      old?.cancel();
      const a = animate(row, [{ transform: `translateY(${dy + carry}px)` }, { transform: "none" }], MOTION.move);
      if (!a) {
        rowAnims.current.delete(key);
        continue;
      }
      rowAnims.current.set(key, a);
      row.dataset.moving = "";
      const done = () => {
        if (rowAnims.current.get(key) !== a) return;
        rowAnims.current.delete(key);
        delete row.dataset.moving;
      };
      a.onfinish = done;
      a.oncancel = done;
    }
  });
  useEffect(() => {
    const anims = rowAnims.current;
    return () => {
      anims.forEach((a) => a.cancel());
      anims.clear();
    };
  }, []);
  // Ao sair do esqueleto de carregamento, a lista aparece esmaecendo.
  useEffect(() => {
    if (props.loaded && !wasLoaded.current) animate(scroller.current, [{ opacity: 0 }, { opacity: 1 }], MOTION.fade);
    wasLoaded.current = props.loaded;
  }, [props.loaded]);
  const [orderChoice, setOrder] = useState<"recentes" | "prioridade">(() => {
    try {
      return localStorage.getItem("inbox:order") === "prioridade" ? "prioridade" : "recentes";
    } catch {
      return "recentes";
    }
  });
  // Com a prioridade desligada, a lista fica só por mais recentes.
  const order = props.usePriority ? orderChoice : "recentes";
  const chooseOrder = (o: "recentes" | "prioridade") => {
    setOrder(o);
    try {
      localStorage.setItem("inbox:order", o);
    } catch {
      // preferência só deste computador
    }
  };

  // Arquivadas ficam fora das abas; adiadas, fora de Abertas e Aguardando até a hora marcada.
  const counts = useMemo(() => {
    const now = Date.now();
    const c: Record<Tab, number> & { arquivadas: number } = { aberta: 0, aguardando: 0, resolvida: 0, todas: 0, arquivadas: 0 };
    for (const chat of props.chats) {
      if (chat.archived) {
        c.arquivadas++;
        continue;
      }
      c.todas++;
      if (chat.status === "resolvida" || !isSnoozed(chat, now)) c[chat.status]++;
    }
    return c;
  }, [props.chats]);

  const filtered = useMemo(() => {
    const q = normalize(deferredQuery.trim());
    const qDigits = PHONE_LIKE.test(deferredQuery.trim()) ? deferredQuery.replace(/\D/g, "") : "";
    const now = Date.now();
    const kept = keptUnread.current;
    const keepUnread = (c: Chat) => {
      if (c.unread > 0 || c.markedUnread) kept.add(c.jid);
      return kept.has(c.jid);
    };
    const list = props.chats.filter(
      (c) =>
        (!onlyUnread || keepUnread(c)) &&
        (showArchived
          ? c.archived
          : !c.archived && (tab === "todas" || (c.status === tab && (tab === "resolvida" || !isSnoozed(c, now))))) &&
        (!label || (label === "__none" ? !c.label && !c.extraLabels.length : c.label === label || c.extraLabels.includes(label))) &&
        (!q || searchText(c).includes(q) || (qDigits.length >= 4 && chatDigits(c).includes(qDigits))),
    );
    const ordered =
      order === "prioridade"
        ? list
            .map((c) => ({ c, s: priorityScore(c, now) }))
            .sort((a, b) => b.s - a.s || b.c.lastAt - a.c.lastAt)
            .map((x) => x.c)
        : list;
    // Fixadas no topo, na ordem em que foram fixadas (a mais recente primeiro).
    const pinned = ordered.filter((c) => c.pinnedAt).sort((a, b) => b.pinnedAt! - a.pinnedAt!);
    return pinned.length ? [...pinned, ...ordered.filter((c) => !c.pinnedAt)] : ordered;
  }, [props.chats, tab, label, deferredQuery, order, showArchived, onlyUnread]);

  const { onVisible } = props;
  useEffect(() => onVisible(filtered.map((c) => c.jid)), [filtered, onVisible]);

  // Busca também no texto das mensagens (servidor), a partir de 2 letras.
  const [found, setHits] = useState<SearchHit[]>([]);
  // Trancada depois da busca, a conversa sai de `byJid` e o resultado dela sai junto, sem esperar outra busca.
  const hits = useMemo(() => found.filter((h) => props.byJid.has(h.chatJid) && !props.byJid.get(h.chatJid)!.locked), [found, props.byJid]);
  const [hitsLoading, setHitsLoading] = useState(false);
  const messageQuery = deferredQuery.trim().length >= 2 ? deferredQuery.trim() : "";
  useEffect(() => {
    if (!messageQuery) {
      setHits([]);
      return;
    }
    let alive = true;
    setHitsLoading(true);
    const timer = setTimeout(() => {
      api
        .search(messageQuery)
        .then((list) => alive && setHits(list))
        .catch(() => alive && setHits([]))
        .finally(() => alive && setHitsLoading(false));
    }, 250);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [messageQuery]);

  useEffect(() => setLimit(PAGE), [tab, label, query, showArchived, onlyUnread]);

  const searchInput = useRef<HTMLInputElement>(null);
  const searching = query.trim() !== "";
  // Nenhum contato bateu, mas a busca no texto das mensagens achou (ou ainda procura): não é "nada encontrado".
  const onlyMessageHits = searching && filtered.length === 0 && !!messageQuery && (hitsLoading || hits.length > 0);
  const clearSearch = () => {
    setQuery("");
    searchInput.current?.focus();
  };
  // Busca por um número que não tem conversa: dá para falar com ele sem salvar contato.
  // `deferredQuery`, a mesma que gerou `filtered`, para o botão não piscar com a lista ainda atrasada.
  const searchNumber =
    searching && filtered.length === 0 && PHONE_LIKE.test(deferredQuery.trim()) ? phoneDigits(deferredQuery) : null;
  const talkToNumber = searchNumber && (
    <Button
      variant="primary"
      icon={<MessageSquareText size={16} aria-hidden />}
      disabled={props.connection.status !== "conectado"}
      title={props.connection.status !== "conectado" ? "Conecte o WhatsApp para começar a conversa" : undefined}
      onClick={() => {
        // Limpa a busca só se abriu: número sem WhatsApp mantém o que foi digitado para corrigir.
        void props.onOpenPhone(`+${searchNumber}`).then((ok) => ok && setQuery(""));
      }}
    >
      Conversar com +{searchNumber}
    </Button>
  );

  return (
    <section className="list-pane" aria-label="Conversas">
      <ResizeHandle cssVar="--inbox-list-w" storageKey="inbox:list-w" initial={360} min={280} max={520} edge="end" reserve={360} label="Largura da lista de conversas" />
      <header className="list-pane__header">
        <div className="split">
          <div className="list-pane__title">
            {account && account.count > 1 && <p className="eyebrow">{account.name}</p>}
            <h1 className="heading-page">Conversas</h1>
          </div>
          <div className="cluster list-pane__actions">
            <Button variant="ghost" aria-label="Nova conversa" title="Nova conversa" icon={<MessageSquarePlus size={18} aria-hidden />} disabled={props.connection.status !== "conectado"} onClick={props.onNewChat} />
            {props.onCalls && <Button variant="ghost" aria-label="Ligações" title="Ligações" icon={<Phone size={18} aria-hidden />} onClick={props.onCalls} />}
            <Button variant="ghost" aria-label="Mensagens favoritas" title="Mensagens favoritas" icon={<Star size={18} aria-hidden />} onClick={props.onStarred} />
            {account && account.count < account.max && (
              <Button variant="ghost" aria-label="Adicionar conta do WhatsApp" title="Adicionar conta do WhatsApp" icon={<UserPlus size={18} aria-hidden />} onClick={() => void desktop()?.addAccount()} />
            )}
            <Button
              variant="ghost"
              aria-label="Recarregar conversas"
              title="Recarregar conversas (busca as mensagens que não chegaram)"
              icon={<RefreshCw size={18} className={refreshing ? "spin" : undefined} aria-hidden />}
              disabled={!props.online || refreshing || (props.connection.status !== "conectado" && props.connection.status !== "reconectando")}
              onClick={props.onRefresh}
            />
            <Button variant="ghost" aria-label="Abrir configurações" title="Configurações" icon={<Settings size={18} aria-hidden />} onClick={props.onSettings} />
          </div>
        </div>
        <ConnectionPill connection={props.connection} online={props.online} />
        <ConnectionHelp connection={props.connection} online={props.online} onReconnect={props.onRefresh} />
        <SearchBox
          ref={searchInput}
          id="chat-search"
          aria-label="Buscar conversa"
          placeholder="Nome, número ou mensagem (Ctrl+K)"
          value={query}
          onChange={setQuery}
        />
        <div className="segmented list-pane__status-tabs" role="tablist" aria-label="Status da conversa">
          {TABS.map((t) => (
            <button
              key={t.id}
              role="tab"
              aria-selected={!showArchived && tab === t.id}
              className="segmented__item"
              data-spring={!showArchived && tab === t.id ? undefined : `tab:${t.id}`}
              aria-label={`${t.label} (${counts[t.id]})`}
              title={t.label}
              onClick={() => {
                setTab(t.id);
                setShowArchived(false);
              }}
            >
              {statusTab(t, counts[t.id])}
            </button>
          ))}
          <TabIndicator active={showArchived ? null : tab}>
            {TABS.map((t) => (
              <span key={t.id} className="segmented__item">
                {statusTab(t, counts[t.id])}
              </span>
            ))}
          </TabIndicator>
        </div>
        <div className="list-pane__filters">
        <Select
          aria-label="Filtrar por etiqueta"
          className="list-pane__label-filter"
          size="compact"
          clearable={false}
          searchable={props.labels.length > 8}
          // O Select do DS trata "" como vazio (mostra "Selecione"); "__all" representa o filtro sem etiqueta escolhida.
          value={label || "__all"}
          onChange={(v) => setLabel(v && v !== "__all" ? v : "")}
          options={[
            { value: "__all", label: "Todas as etiquetas" },
            { value: "__none", label: "Sem etiqueta" },
            ...props.labels.map((l) => ({ value: l, label: l })),
          ]}
        />
        <Select
          aria-label="Ordenar conversas"
          size="compact"
          clearable={false}
          searchable={false}
          value={order}
          onChange={(v) => v && chooseOrder(v as "recentes" | "prioridade")}
          options={[
            { value: "recentes", label: "Mais recentes" },
            ...(props.usePriority ? [{ value: "prioridade", label: "Responder primeiro" }] : []),
          ]}
        />
        <Button
          variant="secondary"
          size="compact"
          className="unread-toggle"
          aria-pressed={onlyUnread}
          data-spring="unread"
          title={onlyUnread ? "Mostrar todas as conversas" : "Ver só as não lidas"}
          onClick={toggleUnread}
        >
          Não lidas
        </Button>
        </div>
        {searching && props.loaded && (
          <div className="search-status" role="status">
            <Search size={14} aria-hidden />
            <p className="search-status__text">
              {onlyMessageHits ? (
                hitsLoading ? (
                  <>Procurando <q>{query.trim()}</q> nas mensagens…</>
                ) : (
                  <>
                    <strong>{hits.length}</strong> {hits.length === 1 ? "mensagem" : "mensagens"} com <q>{query.trim()}</q>
                  </>
                )
              ) : (
                <>
                  <strong>{filtered.length}</strong> {filtered.length === 1 ? "resultado" : "resultados"} para <q>{query.trim()}</q>
                </>
              )}
            </p>
            <Button variant="ghost" size="compact" icon={<X size={14} aria-hidden />} onClick={clearSearch}>
              Limpar busca
            </Button>
          </div>
        )}
      </header>
      <div ref={scroller} className="list-pane__scroll" data-drag-scroll onScroll={peek ? () => onPeek(null) : undefined}>
        {(showArchived || counts.arquivadas > 0) && (
          <button type="button" className="archived-toggle" aria-pressed={showArchived} data-spring="archived" onClick={() => setShowArchived((v) => !v)}>
            {showArchived ? <ArrowLeft size={16} aria-hidden /> : <Archive size={16} aria-hidden />}
            {showArchived ? "Voltar para as conversas" : "Arquivadas"}
            {!showArchived && <span className="segmented__count">{counts.arquivadas}</span>}
          </button>
        )}
        {props.onLockedOpen && !searching && !showArchived && (
          <button type="button" className="archived-toggle" onClick={props.onLockedOpen}>
            <LockKeyhole size={16} aria-hidden />
            Trancadas
          </button>
        )}
        {!props.loaded ? (
          <ul className="chat-list" aria-busy="true" aria-label="Carregando conversas">
            {Array.from({ length: 6 }, (_, i) => (
              <li key={i} className="chat-item chat-item--skeleton" aria-hidden />
            ))}
          </ul>
        ) : onlyMessageHits ? (
          <>
            {talkToNumber && <div className="list-note">{talkToNumber}</div>}
            {hitsLoading ? null : (
              <p className="hint list-note">
                Nenhum contato com <q>{query.trim()}</q>. Veja as mensagens encontradas abaixo.
              </p>
            )}
          </>
        ) : filtered.length === 0 ? (
          <div className="empty">
            <Inbox size={36} aria-hidden />
            <p className="empty__title">
              {!props.chats.length
                ? "Nenhuma conversa ainda"
                : searching
                  ? `Nenhuma conversa para “${query.trim()}”`
                  : showArchived
                    ? "Nenhuma conversa arquivada nestes filtros"
                    : "Nenhuma conversa nestes filtros"}
            </p>
            <p className="hint">
              {!props.chats.length
                ? "Conecte o WhatsApp. As conversas aparecem aqui conforme chegam."
                : searchNumber
                  ? "Você pode falar com esse número sem salvar o contato."
                  : searching
                  ? "Confira a grafia ou limpe a busca para ver todas as conversas."
                  : "Troque a aba de status ou a etiqueta."}
            </p>
            {talkToNumber}
            {searching && (
              <Button variant="secondary" icon={<X size={16} aria-hidden />} onClick={clearSearch}>
                Limpar busca
              </Button>
            )}
          </div>
        ) : (
          <ul className="chat-list">
            {filtered.slice(0, limit).map((c) => (
              <ChatItem key={c.jid} chat={c} selected={c.jid === props.selected} onOpen={props.onOpen} onMenu={openMenu} onPeek={onPeek} onPatch={props.onPatch} />
            ))}
          </ul>
        )}
        {filtered.length > limit && (
          <Button variant="ghost" fullWidth data-spring="more" onClick={() => setLimit((l) => l + PAGE)}>
            Mostrar mais {Math.min(PAGE, filtered.length - limit)}
          </Button>
        )}
        {messageQuery && <MessageHits hits={hits} chats={props.byJid} loading={hitsLoading} active={props.selected && props.focusId ? `${props.selected}/${props.focusId}` : null} onOpen={(jid, id) => props.onOpenAt(jid, id, messageQuery)} />}
      </div>
      {peek && peekChat && <ChatPeek key={peek.jid} chat={peekChat} anchor={peek.rect} />}
      <Exit value={menu && menuChat ? menu : null}>
        {(m) => {
          const c = props.byJid.get(m.jid);
          return c && <ChatItemMenu chat={c} x={m.x} y={m.y} from={m.from} onChange={(patch) => props.onPatch(m.jid, patch)} onLock={props.onLock && (() => props.onLock!(c))} onClose={closeMenu} />;
        }}
      </Exit>
      {fileDrag && !props.panel && (
        <div className="drag-guide" role="status">
          <Paperclip size={14} aria-hidden />
          <span>{canAttach ? "Pare sobre uma conversa para abrir. Solte nela para anexar." : "Sem conexão: dá para abrir conversas, mas não anexar."}</span>
        </div>
      )}
      {props.panel}
      <Exit value={props.lockedChats ? true : null}>
        {() => (
          <LockedFolder chatOpen={!!props.selected} onClose={props.onLockedClose}>
            {(props.lockedChats ?? []).map((c) => (
              <ChatItem key={c.jid} chat={c} selected={c.jid === props.selected} onOpen={props.onOpen} onMenu={openMenu} onPeek={onPeek} onPatch={props.onPatch} />
            ))}
          </LockedFolder>
        )}
      </Exit>
    </section>
  );
}

const PRIORITY_TEXT: Record<Priority, string> = { alta: "alta", media: "média", baixa: "baixa" };

function ClassificationBar({ chat, labels, onChange, onClassify, classifying, jevReady, classifierName }: {
  chat: Chat;
  labels: string[];
  onChange: (patch: ChatPatch) => void;
  onClassify: () => void;
  classifying: boolean;
  jevReady: boolean;
  classifierName: string;
}) {
  return (
    <div className="classify">
      <div className="segmented segmented--status" role="radiogroup" aria-label="Status da conversa">
        {(Object.keys(STATUS_META) as Status[]).map((s) => (
          <button
            key={s}
            role="radio"
            aria-checked={chat.status === s}
            className="segmented__item"
            title={STATUS_META[s].label}
            onClick={() => chat.status !== s && onChange({ status: s })}
          >
            {STATUS_META[s].icon}
            <span>{STATUS_META[s].label}</span>
          </button>
        ))}
      </div>
      <span className="chat-pane__divider" aria-hidden />
      {/* Um seletor só: a primeira etiqueta marcada é a principal, as demais são extras. */}
      <Select
        multiple
        aria-label="Etiquetas (a primeira é a principal)"
        size="compact"
        className="field--label"
        placeholder="Sem etiqueta"
        searchable={labels.length > 8}
        value={[chat.label, ...chat.extraLabels].filter((l): l is string => !!l && labels.includes(l))}
        onChange={(list) => onChange({ label: list[0] ?? null, extraLabels: list.slice(1) })}
        options={labels.map((l) => ({ value: l, label: l }))}
      />
      {(() => {
        // Classificar e o palpite da IA são um controle só: o botão mostra o resultado e refaz ao clicar.
        const ai = chat.ai;
        const detail = ai
          ? [
              `IA: ${ai.label} (${percent(ai.confidence)})`,
              ai.priority && `prioridade ${PRIORITY_TEXT[ai.priority]}`,
              ai.needsReply >= 0.5 && "espera resposta",
              ai.urgent >= 0.5 && "urgente",
              chat.labelSource === "manual" && chat.label !== ai.label && "etiqueta escolhida por você",
              ai.reason,
            ].filter(Boolean).join(" · ")
          : "";
        const title = !jevReady
          ? "Configure a chave do Jev ou da DeepSeek em Configurações › IA"
          : ai
            ? `${detail}\nClique para classificar de novo com ${classifierName}.`
            : `Pedir ao ${classifierName} para classificar esta conversa`;
        return (
          <Button
            variant="secondary"
            size="compact"
            className="classify__ai-button"
            onClick={onClassify}
            disabled={classifying || !jevReady}
            aria-busy={classifying || undefined}
            title={title}
            aria-label={ai ? `Classificado pela IA: ${detail}. Classificar de novo com ${classifierName}` : `Classificar com ${classifierName}`}
            icon={classifying ? <LoaderCircle className="spin" size={16} aria-hidden /> : <Sparkles size={16} aria-hidden />}
          >
            {ai && (
              <span className="classify__ai-text" aria-hidden>
                {ai.label} <span className="classify__ai-pct">{percent(ai.confidence)}</span>
              </span>
            )}
          </Button>
        );
      })()}
      {chat.aiError && (
        <p className="classify__ai classify__ai--error" title={chat.aiError}>
          <TriangleAlert size={14} aria-hidden />
          <span>{chat.aiError}</span>
        </p>
      )}
    </div>
  );
}

/** Em grupo, mensagem recebida chega como "Autor: texto". */
const splitAuthor = messageBody;

const AUTHOR_TONES = 6;
function authorTone(name: string): number {
  let h = 0;
  for (const ch of name) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return h % AUTHOR_TONES;
}

/**
 * Fim das últimas conversas abertas, para reabrir sem esperar o servidor: a tela mostra o que já
 * tinha e troca pela versão do servidor assim que ela chega. Só guarda o fim (não a vista da busca).
 */
const TAIL_CACHE_SIZE = 30;
const tailCache = new Map<string, Message[]>();
function cacheTail(jid: string, list: Message[]) {
  tailCache.delete(jid);
  tailCache.set(jid, list.filter((m) => !m.pending).slice(-120));
  if (tailCache.size > TAIL_CACHE_SIZE) tailCache.delete(tailCache.keys().next().value!);
}

/** Conversa trancada que saiu da vista: a página não fica com cópia do conteúdo dela. */
function forgetChat(jid: string) {
  tailCache.delete(jid);
  for (const forget of [forgetContact, forgetPreview, forgetAudio, forgetTranslations, forgetCrisp]) forget(jid);
}

/** Junta o fim recarregado do servidor sem perder bolhas otimistas pendentes. */
function mergeTail(list: Message[], fresh: Message[]): Message[] {
  const known = new Set(list.map((x) => x.id));
  const added = fresh.filter((x) => !known.has(x.id));
  if (!added.length) return list;
  const pending = list.filter((x) => x.pending);
  // Mesmo segundo: vale a ordem em que o servidor devolveu (a de chegada), para não mudar ao reabrir a conversa.
  const rank = new Map(fresh.map((x, i) => [x.id, i]));
  return [...list.filter((x) => !x.pending), ...added].sort((a, b) => a.at - b.at || (rank.get(a.id) ?? -1) - (rank.get(b.id) ?? -1)).concat(pending);
}

/** Encaixa pelo horário: mensagem atrasada (entregue depois de reconectar) não vai parar no fim. Pendentes ficam por último. */
function insertByTime(list: Message[], m: Message): Message[] {
  let i = list.length;
  while (i > 0 && (list[i - 1].pending || list[i - 1].at > m.at)) i--;
  return [...list.slice(0, i), m, ...list.slice(i)];
}

/** Apagada para todos: o aviso e, se o conteúdo ficou guardado, "Ver mensagem" mostra o que ela dizia. */
function DeletedContent({ m, isGroup, names }: { m: Message; isGroup: boolean; names: string[] }) {
  const [open, setOpen] = useState(false);
  const shown = m.original ? { ...m, ...m.original, deleted: false } : null;
  const caption = shown ? captionOf(shown, splitAuthor(shown, isGroup).body) : "";
  return (
    <>
      <p className="bubble__text bubble__text--deleted">
        <Ban size={14} aria-hidden /> {m.fromMe ? "Você apagou esta mensagem" : "Esta mensagem foi apagada"}
        {shown && (
          <button type="button" className="bubble__retry" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
            {open ? "Ocultar" : "Ver mensagem"}
          </button>
        )}
      </p>
      {open && shown && (
        <div className="bubble__original">
          {shown.media && <MediaView m={shown} caption={caption} />}
          {(!shown.media || caption) && <p className="bubble__text"><WaText text={caption} mentions={names} /></p>}
        </div>
      )}
    </>
  );
}

/** Memo: digitar no campo de mensagem não redesenha o histórico inteiro. */
/** Texto exibido da mensagem (legenda, sem "[Imagem]" nem o nome do arquivo). */
function captionOf(m: Message, body: string): string {
  let caption = m.media ? body.replace(/^\[[^\]]+\]\s*/, "") : body;
  // Documento: o texto começa pelo nome do arquivo, que já aparece no cartão.
  const fileName = m.media?.fileName;
  if (fileName && caption.startsWith(fileName)) caption = caption.slice(fileName.length).trim();
  return caption;
}

/** Primeira das `count` mensagens recebidas mais recentes (onde entra a faixa de não lidas). Se nem todas
 * foram carregadas, fica na mais antiga recebida da lista. */
function firstUnread(list: Message[], count: number): { id: string; count: number } | null {
  if (count <= 0) return null;
  let seen = 0;
  let id: string | null = null;
  for (let i = list.length - 1; i >= 0 && seen < count; i--) {
    const m = list[i];
    if (m.fromMe || m.kind === "system") continue;
    id = m.id;
    seen++;
  }
  return id ? { id, count } : null;
}

function UnreadDivider({ count }: { count: number }) {
  return (
    <div className="unread-divider" role="separator">
      <span>{count === 1 ? "1 mensagem não lida" : `${count} mensagens não lidas`}</span>
    </div>
  );
}

const Messages = memo(function Messages({ messages, isGroup, hasMore, onMore, loadingMore, onPhone, askingPhone, chatName, canAct, targetId, hitId, onReply, onDelete, onCopy, onAuthor, onJump, onReact, onForward, onEdit, onRetry, onDiscard, onMenu, selected, onToggleSelect, onOpenContact, onSaveContact, onCopyText, rich, unreadMark, mentionNames, autoTranslate }: {
  /** Nomes conhecidos (participantes do grupo), para "@Nome Sobrenome" destacar inteiro. */
  mentionNames?: readonly string[];
  /** Exceção de tradução da conversa (null: segue a opção geral). */
  autoTranslate: "on" | "off" | null;
  /** Faixa "N mensagens não lidas" antes desta mensagem (fica até sair da conversa). */
  unreadMark: { id: string; count: number } | null;
  /** Enquete, evento e convite: votar e entrar no grupo. */
  rich: RichActions;
  messages: Message[];
  isGroup: boolean;
  hasMore: boolean;
  /** Sem mais nada guardado aqui: pede as anteriores ao celular (null = desconectado). */
  onPhone: (() => void) | null;
  askingPhone: boolean;
  onMore: () => void;
  loadingMore: boolean;
  chatName: string;
  /** WhatsApp conectado: responder e apagar dependem dele. */
  canAct: boolean;
  /** Mensagem sendo respondida ou editada: fica destacada na conversa. */
  targetId: string | null;
  /** Resultado atual da busca na conversa (Ctrl+F). */
  hitId: string | null;
  onReply: (m: Message) => void;
  onDelete: (m: Message) => void;
  onCopy: (m: Message, quiet?: boolean) => Promise<boolean>;
  onAuthor: (jid: string, name: string) => void;
  onJump: (id: string) => void;
  onReact: (m: Message, emoji: string) => void;
  onForward: (m: Message) => void;
  onEdit: (m: Message) => void;
  onRetry: (m: Message) => void;
  onDiscard: (m: Message) => void;
  /** Botão direito ou "Mais opções": abre o menu da mensagem nesse ponto. */
  onMenu: (m: Message, x: number, y: number, from?: Point) => void;
  /** Modo de seleção (várias mensagens): ids marcados; null = desligado. */
  selected: Set<string> | null;
  onToggleSelect: (m: Message) => void;
  /** "Conversar" no cartão de contato. */
  onOpenContact: (digits: string) => void;
  /** "Salvar contato" no cartão de contato. */
  onSaveContact: (target: ContactTarget) => void;
  onCopyText: (text: string) => void;
}) {
  const parts = messages.map((m) => splitAuthor(m, isGroup));
  const { albums, hidden } = useMemo(() => groupAlbums(messages), [messages]);
  // Autores das mensagens também valem, para o destaque funcionar antes de os participantes carregarem.
  const authorKey = parts.map((p) => p.author ?? "").join("\n");
  const names = useMemo(() => [...(mentionNames ?? []), ...authorKey.split("\n").filter(Boolean)], [mentionNames, authorKey]);
  return (
    <>
      {hasMore ? (
        <Button variant="ghost" size="compact" className="messages__more" onClick={onMore} loading={loadingMore}>
          Carregar mensagens anteriores
        </Button>
      ) : (
        onPhone && (
          <Button variant="ghost" size="compact" className="messages__more" onClick={onPhone} loading={askingPhone}>
            {askingPhone ? "Pedindo ao celular…" : "Buscar mensagens anteriores no celular"}
          </Button>
        )
      )}
      {messages.map((m, i) => {
        const prev = messages[i - 1];
        const newDay = i === 0 || !sameDay(prev.at, m.at);
        const { author, body } = parts[i];
        // Sequência do mesmo remetente em até 5 min vira um bloco: nome e "rabicho" só na primeira.
        const continues = !newDay && prev.fromMe === m.fromMe && parts[i - 1].author === author && m.at - prev.at < 5 * 60_000;
        const caption = captionOf(m, body);
        const sender = m.sender;
        // Fotos/vídeos em sequência: só a primeira aparece, como álbum; a hora e o tique são da última.
        if (hidden.has(m.id)) return null;
        const album = albums.get(m.id) ?? null;
        const shown = album ? album[album.length - 1]! : m;
        // Aviso do grupo ou da conversa (entrou, saiu, temporárias, fixou): linha central, sem balão nem ações.
        if (m.kind === "system") {
          return (
            <div key={m.id} data-message-id={m.id} className="message-row message-row--system">
              {newDay && <div className="day">{dayLabel(m.at)}</div>}
              <p className="notice" title={new Date(m.at).toLocaleString("pt-BR")}>
                {m.text}
              </p>
            </div>
          );
        }
        const richView = isRich(m);
        const link = !m.deleted && !m.media && !m.contacts && !richView ? firstLink(caption) : null;
        const selectable = !!selected && !m.pending && !m.deleted;
        const isSelected = selectable && selected.has(m.id);
        return (
          <div key={m.id} data-message-id={m.id} className={`message-row${selected ? " message-row--selecting" : ""}${isSelected ? " message-row--selected" : ""}${m.fromMe ? " message-row--me" : ""}${continues ? " message-row--cont" : ""}${isGroup && !m.fromMe ? " message-row--group" : ""}${m.id === targetId ? " message-row--target" : ""}${m.id === hitId ? " message-row--hit" : ""}`}>
            {newDay && <div className="day">{dayLabel(m.at)}</div>}
            {unreadMark?.id === m.id && <UnreadDivider count={unreadMark.count} />}
            <div
              className="message-line"
              onDoubleClick={(e) => {
                // Duplo clique na bolha entra no modo de resposta, como no WhatsApp. Ignora
                // controles (botões, links, mídia), bolhas ainda não confirmadas pelo servidor,
                // apagadas e o modo de seleção (ali o clique marca/desmarca).
                if (selected || m.pending || m.deleted || !canAct) return;
                if ((e.target as HTMLElement).closest("button, a, audio, video, input, textarea")) return;
                window.getSelection()?.removeAllRanges();
                onReply(m);
              }}
              onClickCapture={(e) => {
                // Selecionando: clicar em qualquer ponto da mensagem marca/desmarca (links e mídia não abrem).
                if (!selected) return;
                e.preventDefault();
                e.stopPropagation();
                if (selectable) onToggleSelect(m);
              }}
              onContextMenu={(e) => {
                if (selected) return e.preventDefault();
                // Texto selecionado: deixa o menu do sistema (copiar a seleção). Bolha ainda
                // não confirmada pelo servidor não tem ações (só tentar de novo ou descartar).
                if (m.pending || window.getSelection()?.toString().trim()) return;
                e.preventDefault();
                // Pelo teclado (tecla Menu / Shift+F10) não há ponto do mouse: usa o balão e cresce do foco.
                const box = (e.currentTarget.querySelector(".bubble") ?? e.currentTarget).getBoundingClientRect();
                const keyboard = e.clientX === 0 && e.clientY === 0;
                onMenu(m, keyboard ? box.left + 8 : e.clientX, keyboard ? box.bottom : e.clientY, keyboard ? (centerOf(e.target as Element) ?? undefined) : undefined);
              }}
            >
              {selected && (
                <span className="message-check">
                  <input
                    type="checkbox"
                    className="message-check__input"
                    aria-label={isSelected ? "Desmarcar mensagem" : "Selecionar mensagem"}
                    checked={isSelected}
                    disabled={!selectable}
                    onChange={() => {}}
                  />
                  <span className="message-check__box" aria-hidden>
                    <Check size={13} strokeWidth={3} />
                  </span>
                </span>
              )}
              {isGroup && !m.fromMe &&
                (sender && !continues ? (
                  <button type="button" className="author-button" aria-label={`Ver perfil de ${author ?? "participante"}`} onClick={() => onAuthor(sender, author ?? "Participante")}>
                    <Avatar jid={sender} name={author ?? "?"} className={`avatar--author tone-${authorTone(author ?? "?")}`} />
                  </button>
                ) : (
                  <span className={`avatar avatar--author tone-${authorTone(author ?? "?")}`} aria-hidden>
                    {continues ? "" : initials(author ?? "?")}
                  </span>
                ))}
              <div className="bubble-wrap">
              <div className={`bubble${m.fromMe ? " bubble--me" : ""}${m.kind !== "text" && !richView ? " bubble--media" : ""}${richView ? " bubble--rich" : ""}${continues ? " bubble--cont" : ""}${m.media?.type === "sticker" ? " bubble--sticker" : ""}${m.deleted ? " bubble--deleted" : ""}${m.pending ? ` bubble--${m.pending}` : ""}`}>
                {author && !continues &&
                  (sender ? (
                    <button type="button" className={`bubble__author bubble__author--link tone-${authorTone(author)}`} onClick={() => onAuthor(sender, author)}>
                      {author}
                    </button>
                  ) : (
                    <span className={`bubble__author tone-${authorTone(author)}`}>{author}</span>
                  ))}
                {m.forwarded > 0 && !m.deleted && (
                  <span className="bubble__forwarded">
                    <Forward size={12} aria-hidden /> {m.forwarded === 2 ? "Encaminhada muitas vezes" : "Encaminhada"}
                  </span>
                )}
                {m.quoted && (
                  <button type="button" className="quote" onClick={() => onJump(m.quoted!.id)} title="Ir para a mensagem respondida">
                    <span className="quote__author">{quoteAuthor(m.quoted, chatName)}</span>
                    <span className="quote__text"><WaInline text={m.quoted.text} /></span>
                  </button>
                )}
                {m.deleted ? (
                  <DeletedContent m={m} isGroup={isGroup} names={names} />
                ) : richView ? (
                  <RichContent m={m} canAct={canAct} actions={rich} />
                ) : (
                  <>
                    {album ? <AlbumView items={album} onMenu={onMenu} /> : m.media && <MediaView m={m} caption={caption} />}
                    {link && <LinkCard url={link} />}
                    {m.contacts?.length ? (
                      <ContactCards contacts={m.contacts} onOpen={onOpenContact} onCopy={onCopyText} onSave={onSaveContact} />
                    ) : (
                      (!m.media || caption) && <p className="bubble__text"><WaText text={caption} mentions={names} /></p>
                    )}
                    {!m.fromMe && !m.contacts && <Translation m={m} auto={autoTranslate} />}
                  </>
                )}
                {m.pending === "failed" ? (
                  <span className="bubble__time bubble__time--failed" role="alert">
                    Não enviada ·{" "}
                    <button type="button" className="bubble__retry" onClick={() => onRetry(m)} disabled={!canAct}>Tentar de novo</button>
                    {" · "}
                    <button type="button" className="bubble__retry" onClick={() => onDiscard(m)}>Descartar</button>
                  </span>
                ) : (
                  <span className="bubble__meta">
                    {m.starred && !m.deleted && <Star className="bubble__star" size={11} aria-label="Favorita" />}
                    {m.editedAt !== null && !m.deleted && <span className="bubble__edited" title={`Editada em ${new Date(m.editedAt).toLocaleString("pt-BR")}`}>Editada</span>}
                    <time className="bubble__time" dateTime={new Date(shown.at).toISOString()} title={new Date(shown.at).toLocaleString("pt-BR")}>
                      {formatTime(shown.at)}
                    </time>
                    {m.pending === "sending" ? <Clock3 className="bubble__pending" size={11} aria-label="Enviando" /> : m.fromMe && !m.deleted && <AckIcon ack={shown.ack} />}
                  </span>
                )}
              </div>
              {!m.pending && <ReactionList m={m} onReact={onReact} />}
              </div>
              {!m.pending && !selected && <div className="message-actions" role="group" aria-label="Ações da mensagem">
                {!m.deleted && m.kind !== "call" && (
                  <button type="button" className="icon-button icon-button--plain icon-button--small" aria-label="Responder" title="Responder" disabled={!canAct} onClick={() => onReply(m)}>
                    <Reply size={16} aria-hidden />
                  </button>
                )}
                {!m.deleted && m.kind !== "call" && <ReactButton m={m} onReact={onReact} disabled={!canAct} />}
                {!m.deleted && !richView && (!m.media || caption) && <CopyButton m={m} onCopy={onCopy} />}
                {!m.deleted && m.kind !== "call" && (
                  <button type="button" className="icon-button icon-button--plain icon-button--small" aria-label="Encaminhar" title="Encaminhar" disabled={!canAct} onClick={() => onForward(m)}>
                    <Forward size={16} aria-hidden />
                  </button>
                )}
                {canEdit(m) && (
                  <button type="button" className="icon-button icon-button--plain icon-button--small" aria-label="Editar mensagem" title="Editar" disabled={!canAct} onClick={() => onEdit(m)}>
                    <Pencil size={16} aria-hidden />
                  </button>
                )}
                <button type="button" className="icon-button icon-button--plain icon-button--small" aria-label="Apagar mensagem" title="Apagar" onClick={() => onDelete(m)}>
                  <Trash2 size={16} aria-hidden />
                </button>
                <button
                  type="button"
                  className="icon-button icon-button--plain icon-button--small"
                  aria-label="Mais opções"
                  aria-haspopup="menu"
                  title="Mais opções (ou clique com o botão direito)"
                  onClick={(e) => {
                    const r = e.currentTarget.getBoundingClientRect();
                    onMenu(m, r.left, r.bottom + 4, centerOf(e.currentTarget) ?? undefined);
                  }}
                >
                  <MoreVertical size={16} aria-hidden />
                </button>
              </div>}
            </div>
          </div>
        );
      })}
    </>
  );
});

/** A pessoa está olhando o app: janela visível e em foco. Fora disso, a conversa aberta não se marca como lida. */
function useAttending() {
  const read = () => document.visibilityState === "visible" && document.hasFocus();
  const [attending, setAttending] = useState(read);
  useEffect(() => {
    const update = () => setAttending(read());
    window.addEventListener("focus", update);
    window.addEventListener("blur", update);
    document.addEventListener("visibilitychange", update);
    return () => {
      window.removeEventListener("focus", update);
      window.removeEventListener("blur", update);
      document.removeEventListener("visibilitychange", update);
    };
  }, []);
  return attending;
}

/** Uma só para o app: compara a hora em que cada conversa foi aberta. */
const calmOpening = openingGate();

/** O elemento que uma animação move. */
const targetOf = (a: Animation) => (a.effect as KeyframeEffect).target as HTMLElement;

function ChatView({ chat, labels, connected, jevReady, classifierName, onBack, notify, onChat, onOpen, quickReplies, onSetupAi, sendTyping, focus, privateReply, onPrivateReply, onContact, incoming, onIncoming, covered }: {
  /** O vídeo da chamada está por cima desta conversa: nada aqui conta como visto. */
  covered: boolean;
  /** Arquivos soltos sobre esta conversa na lista: entram na bandeja de anexos. */
  incoming: IncomingFiles | null;
  onIncoming: () => void;
  /** Salvar ou editar contato (formulário na raiz). */
  onContact: (target: ContactTarget) => void;
  /** Resposta em particular vinda de um grupo: abre a conversa já citando a mensagem do grupo. */
  privateReply: PrivateReply | null;
  /** "Responder em particular" numa mensagem de grupo. */
  onPrivateReply: (m: Message) => void;
  chat: Chat;
  /** Abre outra conversa (ex.: "Conversar" de um cartão de contato). */
  onOpen: (chat: Chat) => void;
  /** Mensagem para abrir em destaque (vinda da busca); `seq` força reabrir a mesma; `query` abre a pesquisa da conversa com o termo. */
  focus: { id: string; seq: number; query?: string } | null;
  /** Avisar ao contato que você está digitando (preferência). */
  sendTyping: boolean;
  onSetupAi: () => void;
  quickReplies: QuickReply[];
  labels: string[];
  connected: boolean;
  jevReady: boolean;
  classifierName: string;
  onBack: () => void;
  notify: (kind: Toast["kind"], text: string, action?: Toast["action"]) => void;
  onChat: (chat: Chat) => void;
}) {
  const [messages, setMessages] = useState<Message[] | null>(null);
  const messagesRef = useRef<Message[] | null>(null);
  messagesRef.current = messages;
  const [hasMore, setHasMore] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [askingPhone, setAskingPhone] = useState(false);
  // Já nasce com o rascunho: chegando um instante depois, o Enviar animava ao abrir a conversa.
  const [draft, setDraft] = useState(() => drafts.get(chat.jid));
  const [sending, setSending] = useState(false);
  const [classifying, setClassifying] = useState(false);
  // Um painel lateral por vez: notas e lembretes ou perfil.
  const [side, setSide] = useState<"notes" | "profile" | null>(null);
  const notesOpen = side === "notes";
  const [profileTarget, setProfileTarget] = useState<ProfileTarget | null>(null);
  const openProfile = useCallback((target: ProfileTarget) => {
    setProfileTarget(target);
    setSide("profile");
  }, []);
  const [replyTo, setReplyTo] = useState<Message | null>(null);
  // Citação de outra conversa (responder em particular a alguém do grupo).
  const [replyFrom, setReplyFrom] = useState<{ jid: string; name: string; isGroup: boolean } | null>(null);
  const [composeDialog, setComposeDialog] = useState<"poll" | "location" | "sticker" | "camera" | null>(null);
  const [editing, setEditing] = useState<Message | null>(null);
  const [forwarding, setForwarding] = useState<Message[] | null>(null);
  const [selected, setSelected] = useState<Set<string> | null>(null);
  const [pickingContact, setPickingContact] = useState(false);
  const [presence, setPresence] = useState<Presence | null>(null);
  const [deleting, setDeleting] = useState<Message | null>(null);
  const [infoFor, setInfoFor] = useState<Message | null>(null);
  // Menções: participantes carregados no primeiro "@"; escolhas valem até enviar.
  const [participants, setParticipants] = useState<Participant[] | null>(null);
  const [caret, setCaret] = useState(0);
  const [mentionActive, setMentionActive] = useState(0);
  const [mentionClosed, setMentionClosed] = useState(false);
  const picks = useRef<MentionPick[]>([]);
  const [quickActive, setQuickActive] = useState(0);
  const [quickOpen, setQuickOpen] = useState(false);
  const [emojiActive, setEmojiActive] = useState(0);
  const [emojiClosed, setEmojiClosed] = useState(false);
  // Última troca de emoticon (":-)" → 🙂): Backspace logo em seguida desfaz.
  const emoticonSwap = useRef<EmoticonSwap | null>(null);
  const composer = useRef<HTMLTextAreaElement>(null);
  const mirror = useRef<HTMLDivElement>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  // Anexos deixados nesta conversa antes de trocar de conversa voltam para a bandeja.
  const [attachments, setAttachments] = useState<Attachment[]>(() => tray.get(chat.jid));
  const attachmentsRef = useRef(attachments);
  attachmentsRef.current = attachments;
  const sendingRef = useRef(false);
  sendingRef.current = sending;
  useEffect(() => {
    const jid = chat.jid;
    tray.set(jid, []);
    // Saindo no meio de um envio, o que sobrou continua saindo: guardar faria reenviar.
    return () => tray.set(jid, sendingRef.current ? [] : attachmentsRef.current);
  }, [chat.jid]);
  /** Visualização única nos anexos elegíveis (foto, vídeo, voz); volta a desligado após o envio. */
  const [viewOnce, setViewOnce] = useState(false);
  useEffect(() => {
    if (!attachments.length) setViewOnce(false);
  }, [attachments.length]);
  // Imagem aberta no editor: da bandeja (substitui o anexo) ou de uma mensagem (entra na bandeja).
  const [imageEditing, setImageEditing] = useState<{ file: File; attachmentId: number | null; seq: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  // Esc, soltar fora ou sair da janela nem sempre geram dragleave aqui.
  const fileDrag = useFileDrag();
  useEffect(() => {
    if (!fileDrag) setDragging(false);
  }, [fileDrag]);
  const recorder = useRecorder((text) => notify("error", text));
  // O botão do fim troca entre microfone e enviar quando o campo ganha ou perde conteúdo (não a
  // cada tecla): o enviar quica com o ícone girando; o microfone volta girando ao contrário, sem quique
  // (esvaziar o campo acontece o dia todo). O giro é só do ícone: o botão nem sempre é redondo.
  const showSend = !!(recorder.recording || draft.trim() || attachments.length || sending);
  const actionEl = usePulse<HTMLButtonElement>(
    showSend,
    showSend ? [{ transform: "scale(.8)" }, { transform: "none" }] : [],
    MOTION.detail,
  );
  const iconEl = usePulse<SVGSVGElement>(showSend, showSend ? SPIN_IN : SPIN_BACK, showSend ? MOTION.detail : MOTION.fast);
  // Enviar fecha a barra de resposta e a bandeja na hora (a chave nova descarta a saída): animar ali
  // faria a conversa descer uma segunda vez, depois de a mensagem já ter aparecido.
  const [replySent, setReplySent] = useState(0);
  const [traySent, setTraySent] = useState(0);
  const replyWentOut = () => {
    setReplyTo(null);
    setReplyFrom(null);
    setReplySent((n) => n + 1);
  };
  const replyBar = useMemo(() => (replyTo ? { message: replyTo, from: replyFrom } : null), [replyTo, replyFrom]);
  // Anexos ainda sendo lidos: enviar antes mandaria a legenda sozinha, sem o arquivo.
  const reading = useRef(0);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const addFiles = async (files: Iterable<File>) => {
    const jid = chat.jid;
    const valid = [...files]
      .filter((file) => {
        if (file.size <= MAX_ATTACHMENT) return file.size > 0;
        notify("error", `${file.name} passa de 100 MB e não pode ser enviado por aqui.`);
        return false;
      })
      .slice(0, Math.max(0, 10 - attachmentsRef.current.length));
    requestAnimationFrame(() => composer.current?.focus());
    if (!valid.length) return;
    reading.current++;
    const read = await Promise.all(
      valid.map((file) =>
        snapshotFile(file).catch(() => {
          notify("error", `Não deu para ler ${file.name}. Ele foi movido, alterado ou está só na nuvem (OneDrive); baixe para o computador e anexe de novo.`);
          return null;
        }),
      ),
    );
    reading.current--;
    const ok = read.filter((file): file is File => !!file).map(toAttachment);
    if (!ok.length) return;
    // Trocou de conversa durante a leitura: o anexo fica na bandeja da conversa onde foi solto.
    if (mounted.current) setAttachments((list) => [...list, ...ok].slice(0, 10));
    else tray.set(jid, [...tray.get(jid), ...ok].slice(0, 10));
  };
  const removeAttachment = (id: number) =>
    setAttachments((list) => {
      const gone = list.find((a) => a.id === id);
      if (gone?.preview) URL.revokeObjectURL(gone.preview);
      return list.filter((a) => a.id !== id);
    });
  const replaceAttachment = (id: number, file: File) =>
    setAttachments((list) =>
      list.map((a) => {
        if (a.id !== id) return a;
        if (a.preview) URL.revokeObjectURL(a.preview);
        // Mesmo id: é o mesmo anexo com outro arquivo, não um que saiu e outro que entrou.
        return { ...toAttachment(file), id };
      }),
    );
  /** Vira figurinha (WebP 512×512, convertido aqui mesmo) ou volta à foto original. */
  const stickerAttachment = async (a: Attachment, on: boolean) => {
    try {
      const file = on ? await toSticker(a.file) : (a.original ?? a.file);
      setAttachments((list) =>
        list.map((x) => {
          if (x.id !== a.id) return x;
          if (x.preview) URL.revokeObjectURL(x.preview);
          return { ...toAttachment(file), id: a.id, ...(on && { sticker: true, original: a.original ?? a.file }) };
        }),
      );
    } catch (e) {
      notify("error", `Não foi possível converter a imagem em figurinha. ${(e as Error).message}`);
    }
  };
  /** Imagem recebida (ou enviada) vira figurinha na bandeja desta conversa. */
  const stickerFromMessage = async (m: Message) => {
    try {
      const res = await fetch(mediaUrl(m));
      if (!res.ok) throw new Error("Não foi possível abrir a imagem. Ela pode ter expirado no WhatsApp.");
      const blob = await res.blob();
      const file = await toSticker(blob);
      setAttachments((list) => [...list, { ...toAttachment(file), sticker: true, original: new File([blob], m.media?.fileName || `imagem-${m.id}.jpg`, { type: blob.type }) }].slice(0, 10));
      requestAnimationFrame(() => composer.current?.focus());
    } catch (e) {
      notify("error", `Não foi possível converter a imagem em figurinha. ${(e as Error).message}`);
    }
  };
  useEffect(() => {
    recorder.cancel();
    setImageEditing(null);
    setReplyTo(null);
    setReplyFrom(null);
    setComposeDialog(null);
    setEditing(null);
    setForwarding(null);
    setPresence(null);
    setParticipants(null);
    picks.current = [];
  }, [chat.jid]);
  // Veio de "Responder em particular": já abre citando a mensagem do grupo.
  useEffect(() => {
    if (!privateReply || privateReply.to !== chat.jid) return;
    setReplyTo(privateReply.message);
    setReplyFrom({ jid: privateReply.from.jid, name: privateReply.from.name, isGroup: privateReply.from.isGroup });
    requestAnimationFrame(() => composer.current?.focus());
  }, [privateReply, chat.jid]);
  // Solto sobre esta conversa na lista (já aberta ou aberta agora pelo arraste).
  useEffect(() => {
    if (!incoming || incoming.jid !== chat.jid) return;
    addFiles(incoming.files);
    onIncoming();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- addFiles muda a cada render; vale o seq.
  }, [incoming, chat.jid]);
  useEffect(() => {
    const id = requestAnimationFrame(() => composer.current?.focus());
    return () => cancelAnimationFrame(id);
  }, [chat.jid]);
  const ai = useAiStatus();
  const aiReady = isAiReady(ai);
  const usdBrl = useUsdBrl();
  const [drafting, setDrafting] = useState(false);
  const suggest = async () => {
    // Com texto no campo, a IA revisa o que foi escrito em vez de sugerir outra resposta.
    const own = draft.trim();
    setDrafting(true);
    try {
      const { text } = await api.draft(chat.jid, own || undefined);
      setDraft(text);
      requestAnimationFrame(() => composer.current?.focus());
    } catch (e) {
      notify("error", `A ${aiName(ai)} não ${own ? "revisou o texto" : "sugeriu resposta"}. ${(e as Error).message}`);
    } finally {
      setDrafting(false);
    }
  };
  // "Responder" no resumo de um áudio pede o rascunho desta conversa.
  const suggestRef = useRef(suggest);
  suggestRef.current = suggest;
  useEffect(() => {
    const onSuggest = (e: Event) => {
      if ((e as CustomEvent<{ chatJid: string }>).detail.chatJid === chat.jid) void suggestRef.current();
    };
    window.addEventListener("inbox:suggest", onSuggest);
    return () => window.removeEventListener("inbox:suggest", onSuggest);
  }, [chat.jid]);
  const scroller = useRef<HTMLDivElement>(null);
  const stickToBottom = useRef(true);
  const keepOffset = useRef<number | null>(null);
  const pendingFocus = useRef<string | null>(null);
  // Como no WhatsApp: com não lidas, a conversa abre na primeira delas, sob a faixa
  // "N mensagens não lidas"; sem não lidas, abre no fim. A faixa fica até sair da conversa.
  const [unreadAtOpen] = useState(() => chat.unread);
  const [unreadMark, setUnreadMark] = useState<{ id: string; count: number } | null>(null);
  const pendingUnread = useRef(false);
  // Aberta pela busca (mensagens ao redor da achada): o fim da conversa pode não estar carregado.
  const atLatest = useRef(true);
  // Botão "ir para o fim" e quantas mensagens chegaram abaixo enquanto se lia acima.
  const [awayFromBottom, setAwayFromBottom] = useState(false);
  const [newBelow, setNewBelow] = useState(0);
  const [jumpShown, jumpClosing] = useLinger(messages && awayFromBottom ? true : null);
  // Animação da conversa (ver o useLayoutEffect de rolagem): só o que chegou ao vivo no fim anima.
  // Hora do último evento ao vivo (mensagem recebida ou envio): vale por 1 s, para um evento repetido
  // que não muda a lista não deixar a marca ligada para uma releitura posterior.
  const liveTail = useRef(0);
  const shownIds = useRef<string[]>([]);
  const shownHeight = useRef(0);
  const tailAnims = useRef<Animation[]>([]);
  const ackPops = useRef(new Map<string, number>());
  const opened = useRef(false);
  // Conta da abertura (o clique), não de quando as mensagens chegam. A ref evita contar duas vezes no StrictMode.
  const calm = useRef<boolean | null>(null);
  useLayoutEffect(() => {
    calm.current ??= calmOpening(performance.now());
  }, []);
  useEffect(() => () => tailAnims.current.forEach((a) => a.cancel()), []);
  /**
   * Altura do conteúdo sem contar a animação: linha deslocada por `transform` aumenta o `scrollHeight`. Numa
   * rajada isso somava mais de 120 px, a conversa parecia rolada para cima e parava antes do fim.
   */
  const contentHeight = (el: HTMLElement) => {
    if (!tailAnims.current.some((a) => a.playState === "running")) return el.scrollHeight;
    const rows = el.getElementsByClassName("message-row");
    const last = rows[rows.length - 1] as HTMLElement | undefined;
    if (!last) return el.scrollHeight;
    const top = last.offsetTop - (last.offsetParent === el ? 0 : el.offsetTop);
    return Math.max(el.clientHeight, top + last.offsetHeight + parseFloat(getComputedStyle(el).paddingBottom));
  };
  const belowView = (el: HTMLElement) => contentHeight(el) - el.scrollTop - el.clientHeight;

  /** Recarrega a lista em volta de uma mensagem antiga (busca, citação) e rola até ela. */
  const openAround = useCallback(
    async (id: string) => {
      const list = await api.messagesAround(chat.jid, id);
      stickToBottom.current = false;
      atLatest.current = false;
      pendingFocus.current = id;
      setHasMore(true);
      setMessages(list);
    },
    [chat.jid],
  );

  useEffect(() => {
    // Outro resultado da busca nesta mesma conversa e já carregado: só rola até ele, sem recarregar a lista.
    if (focus && messagesRef.current?.some((x) => x.id === focus.id)) {
      jump(focus.id);
      return;
    }
    let alive = true;
    // Sem não lidas, reabre na hora com o que já tinha; com não lidas, a faixa precisa da versão do servidor.
    const cached = !focus && unreadAtOpen <= 0 ? tailCache.get(chat.jid) : undefined;
    setMessages(cached ?? null);
    if (cached) setHasMore(cached.length >= 80);
    stickToBottom.current = !focus;
    atLatest.current = !focus;
    (focus ? api.messagesAround(chat.jid, focus.id) : api.messages(chat.jid))
      .then((list) => {
        if (!alive) return;
        if (cached) {
          // Mantém o que foi carregado acima (Carregar anteriores) e as bolhas que estão saindo agora.
          setMessages((now) => {
            if (!now) return list;
            const firstAt = list[0]?.at ?? Infinity;
            const lastAt = list.at(-1)?.at ?? -Infinity;
            const fresh = new Set(list.map((x) => x.id));
            const kept = now.filter((x) => !x.pending && !fresh.has(x.id));
            // Acima: "Carregar anteriores" feito antes da resposta; abaixo: chegou pelo SSE depois dela.
            const older = kept.filter((x) => x.at < firstAt);
            const newer = kept.filter((x) => x.at > lastAt);
            return [...older, ...list, ...newer, ...now.filter((x) => x.pending)];
          });
          setHasMore((more) => more || list.length >= 80);
          return;
        }
        // Abre já rolado e destacado na mensagem achada (ver o useLayoutEffect abaixo).
        pendingFocus.current = focus?.id ?? null;
        if (!focus && unreadAtOpen > 0) {
          const mark = firstUnread(list, unreadAtOpen);
          setUnreadMark(mark);
          pendingUnread.current = !!mark;
          stickToBottom.current = !mark;
        }
        setMessages(list);
        setHasMore(focus ? true : list.length >= 80);
      })
      .catch((e) => alive && notify("error", e.message));
    return () => {
      alive = false;
    };
  }, [chat.jid, notify, focus, unreadAtOpen]);

  // Rascunho por conversa: volta ao abrir e é guardado enquanto digita (não durante uma edição).
  // Na troca, o texto da conversa anterior ainda está no estado: pula um ciclo para não gravá-lo na nova.
  const draftLoading = useRef(false);
  useEffect(() => {
    draftLoading.current = true;
    setDraft(drafts.get(chat.jid));
  }, [chat.jid]);
  useEffect(() => {
    if (draftLoading.current) {
      draftLoading.current = false;
      return;
    }
    if (!editing) drafts.set(chat.jid, draft);
  }, [chat.jid, draft, editing]);
  // Rascunho trocado de fora (link "abrir conversa" com a conversa já aberta): a caixa acompanha.
  // O que a própria caixa gravou (só espaços vira "") não volta para ela.
  const editingRef = useRef(editing);
  editingRef.current = editing;
  const draftRef = useRef(draft);
  draftRef.current = draft;
  useEffect(
    () =>
      drafts.subscribe(chat.jid, () => {
        const stored = drafts.get(chat.jid);
        const own = draftRef.current.trim() ? draftRef.current : "";
        if (!editingRef.current && stored !== own) setDraft(stored);
      }),
    [chat.jid],
  );

  // `waId`: id da mensagem no WhatsApp, fixo entre as tentativas; "Reenviar" não duplica o que já tinha saído.
  type Outgoing = { text: string; waId: string; quotedId?: string; quotedChat?: string; mentions: string[]; mentionAll?: boolean; failed?: boolean };
  // Payload de cada bolha otimista, para "Tentar de novo".
  const outbox = useRef(new Map<string, Outgoing>());
  // Id real (do WhatsApp) -> id da bolha local que ele substituiu, enquanto o envio não foi confirmado.
  const claimed = useRef(new Map<string, string>());
  // Saiu da conversa com envio falhado: sem bolha para mostrar, o texto volta para o rascunho.
  const alive = useRef(true);
  const toDraft = useCallback(
    (texts: string[]) => {
      const rest = drafts.get(chat.jid);
      drafts.set(chat.jid, [...texts, ...(rest.trim() ? [rest] : [])].join("\n"));
    },
    [chat.jid],
  );
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      const failed = [...outbox.current.values()].filter((o) => o.failed).map((o) => o.text);
      if (failed.length) toDraft(failed);
    };
  }, [toDraft]);

  // Mensagem nova chegando nesta conversa (SSE) vira evento no window.
  useEffect(() => {
    const onMessage = (e: Event) => {
      const m = (e as CustomEvent<Message>).detail;
      if (m.chatJid !== chat.jid) return;
      const el = scroller.current;
      stickToBottom.current = !el || belowView(el) < 120;
      if (!stickToBottom.current && !m.fromMe) setNewBelow((n) => n + 1);
      liveTail.current = performance.now();
      const late = m.fromMe ? claimed.current.get(m.id) : undefined;
      setMessages((list) => {
        if (!list || list.some((x) => x.id === m.id)) return list;
        // Confirmação atrasada de um envio que já tinha falhado: a real entra no lugar da bolha "Não enviada".
        const i = !m.fromMe ? -1 : late ? list.findIndex((x) => x.id === late) : list.findIndex((x) => x.pending === "sending" && x.text === m.text);
        if (i < 0) return insertByTime(list, m);
        if (late) outbox.current.delete(late);
        else claimed.current.set(m.id, list[i].id);
        // De "enviando" direto para enviada ou além: o tique aparece agora.
        if ((m.ack ?? 0) > 1) ackPops.current.set(m.id, performance.now());
        return list.map((x, j) => (j === i ? m : x));
      });
    };
    // Apagada, editada, reação ou status de entrega: troca no lugar.
    const onUpdate = (e: Event) => {
      const m = (e as CustomEvent<Message>).detail;
      if (m.chatJid !== chat.jid) return;
      const before = messagesRef.current?.find((x) => x.id === m.id);
      if (before && m.ack !== null && (before.ack ?? 0) < m.ack && !m.deleted) ackPops.current.set(m.id, performance.now());
      setMessages((list) => {
        const old = list?.find((x) => x.id === m.id);
        if (!list || !old) return list;
        // O horário mudou (o WhatsApp confirmou o envio com o relógio dele): reencaixa na ordem.
        return old.at === m.at ? list.map((x) => (x.id === m.id ? m : x)) : insertByTime(list.filter((x) => x.id !== m.id), m);
      });
      if (m.deleted) {
        setReplyTo((r) => (r?.id === m.id ? null : r));
        setEditing((r) => (r?.id === m.id ? null : r));
      }
    };
    // Apagada para mim: sai da lista.
    const onRemove = (e: Event) => {
      const { chatJid, id } = (e as CustomEvent<{ chatJid: string; id: string }>).detail;
      if (chatJid !== chat.jid) return;
      // O servidor tirou um envio que o WhatsApp não confirmou: a bolha volta como "Não enviada", com o texto.
      const localId = claimed.current.get(id);
      const out = localId && outbox.current.get(localId);
      if (localId && out) {
        out.failed = true;
        setMessages((list) => list && list.map((x) => (x.id === id ? { ...x, id: localId, ack: null, pending: "failed" } : x)));
      } else setMessages((list) => list && list.filter((x) => x.id !== id));
      setReplyTo((r) => (r?.id === id ? null : r));
    };
    window.addEventListener("inbox:message", onMessage);
    window.addEventListener("inbox:update", onUpdate);
    window.addEventListener("inbox:remove", onRemove);
    return () => {
      window.removeEventListener("inbox:message", onMessage);
      window.removeEventListener("inbox:update", onUpdate);
      window.removeEventListener("inbox:remove", onRemove);
    };
  }, [chat.jid]);

  // Guarda o fim desta conversa para a próxima abertura (não a vista em volta de uma busca).
  useEffect(() => {
    if (messages && atLatest.current) cacheTail(chat.jid, messages);
  }, [chat.jid, messages]);

  // O app voltou (servidor reiniciado, WhatsApp reconectado, histórico novo): relê o fim desta conversa.
  // Mensagens que entram pelo histórico não chegam uma a uma pelo SSE.
  useEffect(() => {
    const onResync = () => {
      if (!atLatest.current) return;
      api.messages(chat.jid).then(
        (fresh) => {
          const el = scroller.current;
          stickToBottom.current = !el || belowView(el) < 120;
          if (fresh.length >= 80) setHasMore(true);
          setMessages((list) => {
            if (!list) return list;
            // Também troca as que mudaram (apagada, editada, tique de leitura) enquanto o app esteve fora.
            const byId = new Map(fresh.map((x) => [x.id, x]));
            // Chegaram mais mensagens do que cabe numa página: juntar deixaria um buraco entre a antiga e a nova.
            // Troca pela página nova; as anteriores voltam ao rolar para cima.
            if (fresh.length && !list.some((x) => byId.has(x.id))) return [...fresh, ...list.filter((x) => x.pending)];
            return mergeTail(list.map((x) => byId.get(x.id) ?? x), fresh);
          });
        },
        () => undefined,
      );
    };
    window.addEventListener("inbox:resync", onResync);
    return () => window.removeEventListener("inbox:resync", onResync);
  }, [chat.jid]);

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || !messages) return;
    const live = performance.now() - liveTail.current < 1000;
    liveTail.current = 0;
    let stuck = false;
    // Abrir numa mensagem achada pela busca já rola até ela e a destaca: sem cascata por cima.
    const focused = pendingFocus.current !== null;
    if (pendingFocus.current) {
      const id = pendingFocus.current;
      pendingFocus.current = null;
      jump(id);
    } else if (pendingUnread.current) {
      // Faixa de não lidas no topo da área visível; se o que vem abaixo dela é curto, o navegador para no fim.
      pendingUnread.current = false;
      const divider = el.querySelector<HTMLElement>(".unread-divider");
      if (divider) el.scrollTop += divider.getBoundingClientRect().top - el.getBoundingClientRect().top - 8;
      else el.scrollTop = el.scrollHeight;
    } else if (keepOffset.current !== null) {
      el.scrollTop = el.scrollHeight - keepOffset.current;
      keepOffset.current = null;
    } else if (stickToBottom.current) {
      // Fim do conteúdo, com 1 px de folga para o arredondamento (o navegador limita).
      el.scrollTop = contentHeight(el) - el.clientHeight + 1;
      stuck = true;
    }
    const ids = messages.map((m) => m.id);
    const height = contentHeight(el);
    const grew = height - shownHeight.current;
    const fresh = live && stuck ? freshTail(shownIds.current, ids) : [];
    shownIds.current = ids;
    shownHeight.current = height;
    followSwap(el);
    if (!opened.current) {
      opened.current = true;
      if (calm.current && !focused) cascadeIn(el);
    } else if (fresh.length) {
      enterTail(el, fresh, grew);
    }
    // Só o que acabou de mudar: um registro que sobrou não quica numa renderização posterior.
    for (const [id, at] of ackPops.current) {
      if (performance.now() - at > 1000) continue;
      const ack = el.querySelector(`[data-message-id="${CSS.escape(id)}"] .bubble__ack`);
      animate(ack, TICK_IN, MOTION.detail);
    }
    ackPops.current.clear();
  }, [messages]);

  /** Abrir a conversa: os balões à vista entram em cascata, do mais novo para o mais antigo. */
  const cascadeIn = (el: HTMLElement) => {
    if (motionOff()) return;
    const rows = [...el.querySelectorAll<HTMLElement>(".message-row")];
    const boxes = rows.map((row) => row.getBoundingClientRect());
    for (const { index, delay } of openingCascade(boxes, el.getBoundingClientRect())) {
      animate(rows[index]!.querySelector(".bubble-wrap, .notice"), OPEN_IN, { ...MOTION.panel, delay, fill: "backwards" });
    }
  };

  /** A mensagem real entrou no lugar da provisória (outro elemento): a entrada em curso segue nela, de onde estava. */
  const followSwap = (el: HTMLElement) => {
    for (const a of tailAnims.current) {
      const target = targetOf(a);
      if (target.isConnected || a.playState !== "running") continue;
      const localId = target.closest<HTMLElement>(".message-row")?.dataset.messageId;
      const realId = [...claimed.current].find(([, local]) => local === localId)?.[0];
      const row = realId ? el.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(realId)}"]`) : null;
      const next = target.matches(".message-row") ? row : row?.querySelector(".bubble");
      if (next) (a.effect as KeyframeEffect).target = next;
    }
  };

  /** Balão novo no fim: cresce do canto dele e as linhas visíveis sobem deslizando o que a lista cresceu. */
  const enterTail = (el: HTMLElement, fresh: string[], grew: number) => {
    const rows = el.querySelectorAll<HTMLElement>(".message-row");
    const top = el.getBoundingClientRect().top;
    // Chegou com a subida anterior em andamento: parte de onde as linhas estão agora, sem salto nem fila.
    let carry = 0;
    const running = tailAnims.current.filter((a) => a.playState === "running" && targetOf(a).isConnected);
    const sliding = running.filter((a) => targetOf(a).matches(".message-row"));
    if (sliding[0]) {
      // Montar a mensagem segura este script por alguns quadros, mas a animação segue na tela: o relógio dela
      // aqui está atrasado. Sem acertar, a subida voltaria atrás a cada chegada e a rajada acumularia.
      const start = sliding[0].startTime;
      if (typeof start === "number") sliding[0].currentTime = performance.now() - start;
      carry = transformNow(targetOf(sliding[0])).m42;
    }
    sliding.forEach((a) => a.cancel());
    // O balão que ainda está nascendo termina a entrada dele; só a subida recomeça.
    tailAnims.current = running.filter((a) => !sliding.includes(a));
    // Numa rajada, a mola `move` recomeçaria devagar a cada chegada e a conversa ficaria para trás: retoma com `fast`.
    const slide = Math.abs(carry) > 1 ? MOTION.fast : MOTION.move;
    // Mensagem alta sobe no máximo 160 px; o que faltava da subida anterior entra inteiro, para não saltar.
    const h = Math.min(el.clientHeight, Math.min(160, Math.max(0, grew)) + carry);
    const freshSet = new Set(fresh);
    for (let i = rows.length - 1, n = 0; i >= 0 && n < 25; i--, n++) {
      const row = rows[i]!;
      if (row.getBoundingClientRect().bottom < top - h) break;
      if (h > 0) {
        const a = animate(row, [{ transform: `translateY(${h}px)` }, { transform: "none" }], slide);
        if (a) tailAnims.current.push(a);
      }
      const id = row.dataset.messageId;
      if (!id || !freshSet.has(id)) continue;
      const bubble = row.querySelector<HTMLElement>(".bubble");
      // Cresce do canto de baixo do lado dele (transform-origin em motion.css).
      const a = animate(bubble, BUBBLE_IN, MOTION.bubble);
      if (a) tailAnims.current.push(a);
    }
  };

  // Abrir lê a conversa; com ela aberta, só mensagem nova lê de novo. Marcada como não lida no celular enquanto
  // aberta, fica marcada (ler na hora desfaria a marca no celular). Sem a pessoa olhando (janela atrás, em outra tela
  // ou minimizada), espera o foco: ler na hora fechava o toast da mensagem logo depois de ele aparecer. Coberta pelo
  // vídeo da chamada também espera: o contato não recebe "lida" do que ninguém viu.
  const attending = useAttending() && !covered;
  const openedJid = useRef<string | null>(null);
  useEffect(() => {
    if (!attending) return;
    const opened = openedJid.current !== chat.jid;
    openedJid.current = chat.jid;
    if (chat.unread <= 0 && !(opened && chat.markedUnread)) return;
    onChat({ ...chat, unread: 0, markedUnread: false });
    api.read(chat.jid).then(onChat).catch(() => undefined);
  }, [attending, chat.jid, chat.unread, chat.markedUnread, onChat]);

  // Estável entre renders para o memo de <Messages>; lê a lista atual pela ref.
  const oldestAt = useRef<number | null>(null);
  oldestAt.current = messages?.[0]?.at ?? null;
  // Trava síncrona: a rolagem chama loadMore várias vezes antes de o estado `loadingMore` renderizar.
  const loadingOlder = useRef(false);
  const loadMore = useCallback(async () => {
    const before = oldestAt.current;
    if (before === null || loadingOlder.current) return;
    loadingOlder.current = true;
    setLoadingMore(true);
    try {
      const older = await api.messages(chat.jid, before);
      keepOffset.current = scroller.current ? scroller.current.scrollHeight - scroller.current.scrollTop : null;
      setHasMore(older.length >= 80);
      setMessages((list) => {
        // O corte inclui o segundo da mais antiga: descarta as que já estão na tela.
        const known = new Set((list ?? []).map((x) => x.id));
        return [...older.filter((x) => !known.has(x.id)), ...(list ?? [])];
      });
    } catch (e) {
      notify("error", (e as Error).message);
    } finally {
      loadingOlder.current = false;
      setLoadingMore(false);
    }
  }, [chat.jid, notify]);

  // Histórico do celular: o pedido sai na hora e as mensagens chegam depois, em lote. Confere a cada
  // 3 s se apareceu algo antes da mais antiga; em 30 s sem nada, avisa. A conversa troca = componente novo.
  const askPhone = useCallback(async () => {
    const before = oldestAt.current;
    if (before === null) return;
    setAskingPhone(true);
    try {
      await api.fetchOlder(chat.jid);
      for (let waited = 0; waited < PHONE_HISTORY_WAIT && mounted.current; waited += 3000) {
        await new Promise((r) => setTimeout(r, 3000));
        const older = await api.messages(chat.jid, before).catch(() => [] as Message[]);
        if (!mounted.current || !older.length) continue;
        keepOffset.current = scroller.current ? scroller.current.scrollHeight - scroller.current.scrollTop : null;
        setHasMore(older.length >= 80);
        setMessages((list) => {
          const known = new Set((list ?? []).map((x) => x.id));
          return [...older.filter((x) => !known.has(x.id)), ...(list ?? [])];
        });
        return;
      }
      if (mounted.current) notify("error", "O celular não mandou mensagens anteriores. Ele precisa estar online; se a conversa começou aqui, não há mais.");
    } catch (e) {
      notify("error", (e as Error).message);
    } finally {
      if (mounted.current) setAskingPhone(false);
    }
  }, [chat.jid, notify]);

  // Seta "ir para o fim": desce até a última mensagem (recarrega o fim se a conversa veio da busca).
  // Texto do cabeçalho: digitando/gravando (verde), online (verde) ou "visto por último" (cinza); sem nada, mostra o telefone.
  const presenceText = useMemo((): { text: string; live: boolean } | null => {
    if (!presence) return null;
    if (presence.state === "recording") return { text: "gravando áudio…", live: true };
    if (presence.state === "composing") return { text: chat.isGroup ? "alguém está digitando…" : "digitando…", live: true };
    if (chat.isGroup) return null;
    if (presence.state === "available") return { text: "online", live: true };
    // Offline: só mostra o "visto por último" quando o contato deixa ver (privacidade); sem isso, nada.
    if (presence.state === "unavailable" && presence.lastSeen) return { text: lastSeenLabel(presence.lastSeen), live: false };
    return null;
  }, [presence, chat.isGroup]);
  // O status do cabeçalho entra subindo quando troca. O primeiro que se sabe ("online", "visto por último") faz
  // parte de abrir a conversa e aparece parado; "digitando…" é sempre novidade.
  const whoEl = useRef<HTMLSpanElement>(null);
  const shownStatus = useRef<string | null>(null);
  const typing = presence?.state === "composing" || presence?.state === "recording";
  useLayoutEffect(() => {
    const before = shownStatus.current;
    const text = presenceText?.text ?? null;
    shownStatus.current = text;
    if (text === before || (before === null && !typing)) return;
    whoEl.current?.querySelectorAll(".hint").forEach((hint) => animate(hint, STATUS_IN, MOTION.fast));
  }, [presenceText, typing]);

  const jumpToEnd = async () => {
    setNewBelow(0);
    if (!atLatest.current) {
      try {
        const list = await api.messages(chat.jid);
        atLatest.current = true;
        stickToBottom.current = true;
        setHasMore(list.length >= 80);
        setMessages(list);
      } catch (e) {
        notify("error", (e as Error).message);
      }
      return;
    }
    const el = scroller.current;
    el?.scrollTo({ top: el.scrollHeight, behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  };

  const pendingSeq = useRef(0);
  const deliver = useCallback(
    async (localId: string) => {
      const out = outbox.current.get(localId);
      if (!out) return;
      const startedAt = Date.now();
      out.failed = false;
      // Ids reais que já ocuparam o lugar desta bolha (um por tentativa).
      const realIds = () => [...claimed.current].filter(([, local]) => local === localId).map(([real]) => real);
      const forget = () => {
        outbox.current.delete(localId);
        for (const real of realIds()) claimed.current.delete(real);
      };
      setMessages((list) => list && list.map((x) => (x.id === localId ? { ...x, pending: "sending" } : x)));
      // Se a bolha já foi trocada pela real (SSE) ou a real já está no fim da conversa, some com a local.
      const settle = (fresh: Message[]) => {
        // Pelo id quando o SSE já mostrou a real; o horário dela é o do WhatsApp, não serve sozinho de prova.
        const real = realIds();
        const sent = fresh.some((x) => real.includes(x.id) || (x.fromMe && x.text === out.text && x.at >= startedAt - 5_000));
        setMessages((list) => {
          if (!list) return list;
          const merged = mergeTail(list, fresh);
          return sent ? merged.filter((x) => x.id !== localId) : merged;
        });
        return sent;
      };
      let timer: ReturnType<typeof setTimeout> | undefined;
      try {
        // O servidor espera a conexão voltar (até 60 s) e a confirmação do WhatsApp (até 20 s); sem resposta em 95 s,
        // confere se saiu antes de marcar falha.
        const timeout = new Promise<never>((_, reject) => {
          timer = setTimeout(() => reject(new Error("O app não respondeu ao envio. Clique em Reenviar.")), 95_000);
        });
        const updated = await Promise.race([
          api.send(chat.jid, out.text, { id: out.waId, quotedId: out.quotedId, quotedChat: out.quotedChat, mentions: out.mentions.length ? out.mentions : undefined, mentionAll: out.mentionAll }),
          timeout,
        ]);
        clearTimeout(timer);
        forget();
        onChat(updated);
        // A versão real chega pelo SSE e já substitui a bolha; se não chegou, recarrega o fim da conversa.
        setMessages((list) => list && list.filter((x) => x.id !== localId));
        api.messages(chat.jid).then(
          (fresh) => setMessages((list) => (list ? mergeTail(list, fresh) : list)),
          () => undefined,
        );
      } catch (e) {
        clearTimeout(timer);
        const sent = await api.messages(chat.jid).then(settle, () => false);
        if (sent) return forget();
        const real = realIds();
        if (!alive.current) {
          // A real pode ter ficado no cache desta conversa (o aviso de remoção chegou com ela fechada).
          const tail = tailCache.get(chat.jid);
          if (tail) tailCache.set(chat.jid, tail.filter((x) => !real.includes(x.id)));
          // Se já falhou com a conversa aberta, a saída dela levou o texto para o rascunho.
          if (!out.failed) toDraft([out.text]);
          forget();
          return notify("error", `Mensagem para ${chat.name} não enviada; o texto voltou para o rascunho. ${(e as Error).message}`);
        }
        out.failed = true;
        // Também a real que o SSE pôs no lugar e o servidor já tirou (o aviso de remoção pode não ter chegado).
        setMessages((list) => list && list.map((x) => ((x.id === localId && x.pending === "sending") || real.includes(x.id) ? { ...x, id: localId, ack: null, pending: "failed" } : x)));
        notify("error", `Mensagem não enviada. ${(e as Error).message}`, { label: "Reenviar", run: () => void deliver(localId) });
      }
    },
    [chat.jid, chat.name, notify, onChat, toDraft],
  );
  const retry = useCallback((m: Message) => void deliver(m.id), [deliver]);
  const discard = useCallback((m: Message) => {
    outbox.current.delete(m.id);
    setMessages((list) => list && list.filter((x) => x.id !== m.id));
  }, []);

  const send = async () => {
    const text = draft.trim();
    if ((!text && !attachments.length) || sending) return;
    stopTyping();
    if (editing) {
      // Otimista: o texto novo aparece na hora; volta ao original se o servidor recusar.
      const original = editing;
      setEditing(null);
      setDraft(drafts.get(chat.jid));
      if (text === original.text) return;
      replaceMessage({ ...original, text, editedAt: Date.now() });
      try {
        replaceMessage(await api.editMessage(chat.jid, original.id, text));
      } catch (e) {
        replaceMessage(original);
        notify("error", `Mensagem não editada. ${(e as Error).message}`);
      }
      return;
    }
    if (reading.current) return notify("error", "Aguarde: o anexo ainda está sendo lido.");
    stickToBottom.current = true;
    liveTail.current = performance.now();
    const quotedId = replyTo?.id;
    // Resposta em particular: a citada é do grupo; anexo e voz saem sem a citação.
    const quotedChat = replyTo && replyFrom ? replyFrom.jid : undefined;
    const mediaQuotedId = quotedChat ? undefined : quotedId;
    const quoteIsGroup = replyFrom ? replyFrom.isGroup : chat.isGroup;
    if (!attachments.length) {
      // Otimista: a bolha aparece na hora e o campo libera; o servidor confirma depois.
      const withMentions = applyMentions(text, picks.current);
      const localId = `local-${++pendingSeq.current}`;
      const quoted = replyTo
        ? { id: replyTo.id, text: splitAuthor(replyTo, quoteIsGroup).body, fromMe: replyTo.fromMe, author: replyTo.fromMe ? null : splitAuthor(replyTo, quoteIsGroup).author }
        : null;
      // "@todos" (ou "@all") digitado à mão também menciona o grupo inteiro.
      const mentionAll = chat.isGroup && (withMentions.mentionAll || /(^|\s)@(todos|all)(?=$|[\s.,;:!?])/i.test(text));
      outbox.current.set(localId, { text: withMentions.text, waId: newMessageId(), quotedId, quotedChat, mentions: withMentions.mentions, mentionAll: mentionAll || undefined });
      setMessages((list) => [
        ...(list ?? []),
        { chatJid: chat.jid, id: localId, fromMe: true, at: Date.now(), text: withMentions.text, kind: "text", media: null, contacts: null, quoted, deleted: false, sender: null, ack: null, editedAt: null, reactions: [], extra: null, poll: null, starred: false, forwarded: 0, pending: "sending" },
      ]);
      setDraft("");
      replyWentOut();
      picks.current = [];
      void deliver(localId);
      return;
    }
    setSending(true);
    try {
      // A legenda vai no primeiro anexo; os outros seguem sem texto, como no WhatsApp.
      // A resposta (citação) vai só no primeiro.
      // Figurinha e voz não levam legenda (o WhatsApp ignora): o texto vai no primeiro anexo que não é nenhum dos dois.
      const captionAt = attachments.findIndex((a) => !a.sticker && !a.voice);
      // 2+ fotos/vídeos vão como álbum (uma bolha no celular). Religado em 08/12/2026 no servidor Rust:
      // cabeçalho confirmado em ~1,6 s e fotos agrupadas no celular (PR #188).
      const album = outgoingAlbum(attachments, viewOnce, (a) => !a.voice && !a.sticker && canViewOnce(a));
      if (album.length) {
        const files = await Promise.all(album.map((a) => fileToOutgoing(a.file, a === attachments[captionAt] && text ? text : undefined)));
        onChat(await api.sendAlbum(chat.jid, files, album[0] === attachments[0] ? mediaQuotedId : undefined));
        for (const a of album) removeAttachment(a.id);
        // Já foram: se um anexo seguinte falhar, "enviar" de novo não repete a legenda nem a citação.
        if (text && album.includes(attachments[captionAt]!)) setDraft("");
        if (album[0] === attachments[0]) replyWentOut();
      }
      for (const [i, a] of attachments.entries()) {
        if (album.includes(a)) continue;
        const base = a.voice ?? (await fileToOutgoing(a.file, i === captionAt && text ? text : undefined, !!a.sticker));
        const file = viewOnce && canViewOnce(a) ? { ...base, viewOnce: true } : base;
        onChat(await api.sendMedia(chat.jid, i === 0 && mediaQuotedId ? { ...file, quotedId: mediaQuotedId } : file));
        removeAttachment(a.id);
        // Já foram: se um anexo seguinte falhar, "enviar" de novo não repete a legenda nem a citação.
        if (i === captionAt && text) setDraft("");
        if (i === 0) replyWentOut();
      }
      setTraySent((n) => n + 1);
      setViewOnce(false);
      // Só figurinhas/voz e havia texto: o texto fica no campo para ir como mensagem separada.
      if (captionAt >= 0 || !text) setDraft("");
      replyWentOut();
      picks.current = [];
    } catch (e) {
      notify("error", `Mensagem não enviada. ${(e as Error).message}`);
    } finally {
      setSending(false);
    }
  };

  // Rascunho proposto pela IA (MCP): enviar vai pelo servidor; editar traz texto, citação e anexo para o campo.
  const [pendingBusy, setPendingBusy] = useState(false);
  const sendPending = async () => {
    setPendingBusy(true);
    stickToBottom.current = true;
    try {
      onChat(await api.sendPendingDraft(chat.jid));
    } catch (e) {
      notify("error", `Rascunho não enviado. ${(e as Error).message}`);
    } finally {
      setPendingBusy(false);
    }
  };
  const editPending = async () => {
    setPendingBusy(true);
    try {
      const d = await api.pendingDraft(chat.jid);
      setDraft(d.text);
      if (d.quoted) {
        setReplyTo(d.quoted);
        setReplyFrom(null);
      }
      if (d.media) {
        const blob = await (await fetch(api.pendingDraftMediaUrl(chat.jid))).blob();
        addFiles([new File([blob], d.media.fileName, { type: d.media.mimetype })]);
      }
      onChat(await api.clearPendingDraft(chat.jid));
      requestAnimationFrame(() => composer.current?.focus());
    } catch (e) {
      notify("error", `Não foi possível abrir o rascunho. ${(e as Error).message}`);
    } finally {
      setPendingBusy(false);
    }
  };
  const discardPending = async () => {
    setPendingBusy(true);
    try {
      onChat(await api.clearPendingDraft(chat.jid));
    } catch (e) {
      notify("error", (e as Error).message);
    } finally {
      setPendingBusy(false);
    }
  };

  const sendVoice = async () => {
    setSending(true);
    stickToBottom.current = true;
    let voice: OutgoingMedia | null = null;
    try {
      voice = await recorder.finish();
      if (!voice) return notify("error", "Gravação curta demais; segure por pelo menos meio segundo.");
      onChat(await api.sendMedia(chat.jid, replyTo && !replyFrom ? { ...voice, quotedId: replyTo.id } : voice));
      replyWentOut();
    } catch (e) {
      // Não perde a gravação: volta para a bandeja de anexos, pronta para reenviar.
      if (voice) {
        const ready = voice;
        const bytes = Uint8Array.from(atob(voice.data), (c) => c.charCodeAt(0));
        const name = `Mensagem de voz (${clock(voice.seconds ?? 0)}).ogg`;
        setAttachments((list) => [...list, { ...toAttachment(new File([bytes], name, { type: "audio/ogg" })), voice: ready }]);
      }
      notify("error", `Áudio não enviado${voice ? "; ele ficou nos anexos para reenviar" : ""}. ${(e as Error).message}`);
    } finally {
      setSending(false);
    }
  };

  // "/" no começo do campo (ou o botão de raio) abre as respostas rápidas.
  const query = quickQuery(draft);
  const quickItems = quickOpen || query !== null
    ? quickReplies.filter((q) => q.shortcut.startsWith(query ?? "")).slice(0, 8)
    : [];
  const showQuick = quickItems.length > 0;
  useEffect(() => setQuickActive(0), [query, quickOpen]);
  const pickQuick = (q: QuickReply) => {
    setDraft(fillQuickReply(q.text, chat.name));
    setQuickOpen(false);
    requestAnimationFrame(() => composer.current?.focus());
  };

  // "@" abre a lista de quem mencionar: participantes do grupo ou o próprio contato.
  const mention = showQuick ? null : mentionQuery(draft, caret);
  // Em grupo carrega já ao abrir: os nomes também destacam "@Nome Sobrenome" nos balões.
  useEffect(() => {
    if (participants !== null || (mention === null && !chat.isGroup)) return;
    if (!chat.isGroup) {
      setParticipants([{ jid: chat.jid, name: chat.name, phone: chat.phone, admin: false, me: false }]);
      return;
    }
    if (!connected) return;
    let alive = true;
    api
      .participants(chat.jid)
      .then((list) => alive && setParticipants(list))
      .catch((e: Error) => {
        if (!alive) return;
        setParticipants([]);
        notify("error", `Não foi possível carregar os participantes. ${e.message}`);
      });
    return () => {
      alive = false;
    };
  }, [mention !== null, participants, chat, connected, notify]);
  const mentionNames = useMemo(() => participants?.filter((p) => !p.me).map(mentionLabel), [participants]);
  const mentionItems = mention !== null && participants && !mentionClosed ? filterParticipants(participants, mention, chat.isGroup) : [];
  const showMention = mentionItems.length > 0;
  useEffect(() => {
    setMentionActive(0);
    setMentionClosed(false);
  }, [mention]);
  const pickMention = (p: Participant) => {
    const label = mentionLabel(p);
    const next = insertMention(draft, caret, label);
    if (!picks.current.some((x) => x.jid === p.jid)) picks.current.push({ label, jid: p.jid });
    setDraft(next.text);
    setCaret(next.caret);
    requestAnimationFrame(() => {
      composer.current?.focus();
      composer.current?.setSelectionRange(next.caret, next.caret);
    });
  };

  // ":" + 2 letras abre as sugestões de emoji (":joinha" → 👍), como no WhatsApp.
  const emojiQ = showQuick || showMention ? null : emojiQuery(draft, caret);
  const emojiData = useEmojiData(emojiQ !== null);
  const emojiItems = emojiQ !== null && emojiData && !emojiClosed ? searchEmoji(emojiQ, emojiData.EMOJIS, 8) : [];
  const showEmoji = emojiItems.length > 0;
  useEffect(() => {
    setEmojiActive(0);
    setEmojiClosed(false);
  }, [emojiQ]);
  // Tradução do que está sendo escrito (Tab): só quando o idioma da conversa difere do padrão.
  const translateCfg = useTranslateConfig();
  const lastIncomingId = messages?.findLast((m) => !m.fromMe && m.kind === "text")?.id ?? null;
  const [chatLang, setChatLang] = useState<string | null>(null);
  const [translating, setTranslating] = useState(false);
  useEffect(() => {
    let alive = true;
    setChatLang(null);
    // Servidor sem tradução (app Tauri): não há rota do idioma da conversa.
    if (!translateCfg) return;
    api
      .chatLanguage(chat.jid)
      .then((r) => alive && setChatLang(r.lang))
      .catch(() => undefined);
    return () => {
      alive = false;
    };
  }, [chat.jid, chat.translateLang, lastIncomingId, translateCfg?.lang]);
  const translateTarget = chatLang && translateCfg && chatLang !== translateCfg.lang ? chatLang : null;
  const canTranslateDraft = !!translateTarget && !chat.locked && !editing && !showMention && !showEmoji && !showQuick && !!draft.trim() && connected;
  const translateDraft = async () => {
    const el = composer.current;
    if (!el || translating || !draft.trim()) return;
    const original = draft;
    setTranslating(true);
    try {
      const r = await api.translate(chat.jid, original);
      // O texto mudou enquanto traduzia: o resultado não vale mais.
      if (composer.current?.value !== original || r.text === original) return;
      // insertText sobre a seleção total mantém a pilha de desfazer nativa (Ctrl+Z volta ao original).
      el.focus();
      el.select();
      if (!document.execCommand("insertText", false, r.text)) {
        setDraft(r.text);
        requestAnimationFrame(() => el.setSelectionRange(r.text.length, r.text.length));
      }
    } catch (e) {
      notify("error", `Não foi possível traduzir. ${(e as Error).message}`);
    } finally {
      setTranslating(false);
    }
  };
  const pickEmoji = (e: Emoji) => {
    const next = insertEmojiShortcut(draft, caret, e.char);
    rememberEmoji(e.char);
    setDraft(next.text);
    setCaret(next.caret);
    requestAnimationFrame(() => {
      composer.current?.focus();
      composer.current?.setSelectionRange(next.caret, next.caret);
    });
  };
  // Botão de emoji: entra no lugar da seleção do campo; o painel continua aberto para mais de um.
  const insertEmoji = (emoji: string) => {
    const el = composer.current;
    const start = el?.selectionStart ?? draft.length;
    const next = insertAt(draft, start, el?.selectionEnd ?? start, emoji);
    setDraft(next.text);
    setCaret(next.caret);
    requestAnimationFrame(() => composer.current?.setSelectionRange(next.caret, next.caret));
  };

  // ---- ações da mensagem (callbacks estáveis para o memo de <Messages>)

  /** Reinicia uma animação de uma vez na linha da mensagem (pular para a citada, reagir). */
  const flashRow = useCallback((id: string, cls: string) => {
    const row = scroller.current?.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(id)}"]`);
    if (!row) return;
    row.classList.remove(cls);
    void row.offsetWidth;
    row.classList.add(cls);
  }, []);

  const reply = useCallback((m: Message) => {
    setReplyTo(m);
    setReplyFrom(null);
    requestAnimationFrame(() => composer.current?.focus());
  }, []);
  const copy = useCallback(
    // quiet: o botão da bolha confirma no próprio ícone; o menu ainda usa o toast.
    (m: Message, quiet = false) => {
      // Mídia: copia só a legenda, sem o "[Imagem]" do começo.
      const text = captionOf(m, splitAuthor(m, chat.isGroup).body);
      return navigator.clipboard.writeText(text).then(
        () => {
          if (!quiet) notify("success", "Texto copiado.");
          return true;
        },
        () => {
          notify("error", "Não foi possível copiar.");
          return false;
        },
      );
    },
    [chat.isGroup, notify],
  );
  const copyFile = useCallback(
    (m: Message) =>
      void copyMedia(m).then(
        (done) => notify("success", done),
        (e: Error) => notify("error", e.message),
      ),
    [notify],
  );
  const copyFiles = useCallback(
    (list: Message[]) =>
      void copyMediaFiles(list).then(
        (done) => notify("success", done),
        (e: Error) => notify("error", e.message),
      ),
    [notify],
  );
  const editImage = useCallback(
    async (m: Message) => {
      try {
        const res = await fetch(mediaUrl(m));
        if (!res.ok) throw new Error("Não foi possível abrir a imagem. Ela pode ter expirado no WhatsApp.");
        const blob = await res.blob();
        const type = blob.type || m.media?.mimetype || "";
        if (!canEditImage(type)) throw new Error("Este formato de imagem não pode ser editado.");
        const name = m.media?.fileName || `imagem-${m.id}.${type === "image/png" ? "png" : "jpg"}`;
        setImageEditing({ file: new File([blob], name, { type }), attachmentId: null, seq: Date.now() });
      } catch (e) {
        notify("error", e instanceof Error ? e.message : String(e));
      }
    },
    [notify],
  );
  const askDelete = useCallback((m: Message) => setDeleting(m), []);
  const replaceMessage = (updated: Message) => setMessages((list) => list && list.map((x) => (x.id === updated.id ? updated : x)));
  const react = useCallback(
    async (m: Message, emoji: string) => {
      const reactions = [...m.reactions.filter((r) => !r.fromMe), ...(emoji ? [{ emoji, fromMe: true, name: "Você" }] : [])];
      setMessages((list) => list && list.map((x) => (x.id === m.id ? { ...x, reactions } : x)));
      if (emoji) requestAnimationFrame(() => flashRow(m.id, "message-row--reacted"));
      try {
        const updated = await api.react(chat.jid, m.id, emoji);
        setMessages((list) => list && list.map((x) => (x.id === updated.id ? updated : x)));
      } catch (e) {
        setMessages((list) => list && list.map((x) => (x.id === m.id ? { ...x, reactions: m.reactions } : x)));
        notify("error", `Reação não enviada. ${(e as Error).message}`);
      }
    },
    [chat.jid, notify, flashRow],
  );
  const forward = useCallback((m: Message) => setForwarding([m]), []);
  const copyText = useCallback(
    (text: string) => void navigator.clipboard.writeText(text).then(() => notify("success", "Número copiado."), () => notify("error", "Não foi possível copiar.")),
    [notify],
  );
  const openContact = useCallback(
    (digits: string) => void api.openChat({ phone: digits }).then(onOpen, (e: Error) => notify("error", `Não foi possível abrir a conversa. ${e.message}`)),
    [onOpen, notify],
  );
  const startSelect = useCallback((m: Message) => setSelected(new Set(m.pending || m.deleted ? [] : [m.id])), []);
  const toggleSelect = useCallback(
    (m: Message) =>
      setSelected((cur) => {
        if (!cur) return cur;
        const next = new Set(cur);
        if (!next.delete(m.id)) next.add(m.id);
        return next;
      }),
    [],
  );
  // Na ordem da conversa, como o WhatsApp copia e encaminha.
  const selectedMessages = useMemo(() => (selected && messages ? messages.filter((m) => selected.has(m.id)) : []), [selected, messages]);
  const copySelected = useCallback(() => {
    const text = selectionText(selectedMessages, (m) => {
      const { author, body } = splitAuthor(m, chat.isGroup);
      return { author: m.fromMe ? "Você" : (chat.isGroup ? author : chat.name) ?? "Participante", text: m.media ? body : captionOf(m, body) };
    });
    // Com mídia na seleção, vão os arquivos (colar em pasta, e-mail, outro chat); o texto segue junto se houver.
    if (canCopyFiles() && selectedMessages.some((m) => m.media)) {
      const hasText = selectedMessages.some((m) => !m.media || captionOf(m, splitAuthor(m, chat.isGroup).body));
      void copyMediaFiles(selectedMessages, hasText ? text : "").then(
        (done) => {
          notify("success", done);
          setSelected(null);
        },
        (e: Error) => notify("error", e.message),
      );
      return;
    }
    void navigator.clipboard.writeText(text).then(
      () => {
        notify("success", selectedMessages.length === 1 ? "Mensagem copiada." : `${selectedMessages.length} mensagens copiadas.`);
        setSelected(null);
      },
      () => notify("error", "Não foi possível copiar."),
    );
  }, [selectedMessages, chat.isGroup, chat.name, notify]);
  useEffect(() => {
    if (!selected) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !forwarding) setSelected(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selected, forwarding]);
  const star = useCallback(
    async (m: Message) => {
      const starred = !m.starred;
      setMessages((list) => list && list.map((x) => (x.id === m.id ? { ...x, starred } : x)));
      // A estrela quica só quando é marcada agora; as que já vêm com a conversa ficam paradas.
      if (starred) requestAnimationFrame(() => animate(document.querySelector(`[data-message-id="${CSS.escape(m.id)}"] .bubble__star`), POP_IN, MOTION.detail));
      try {
        const { message, synced } = await api.star(chat.jid, m.id, starred);
        if (message) setMessages((list) => list && list.map((x) => (x.id === message.id ? message : x)));
        notify(synced ? "success" : "error", synced ? (starred ? "Mensagem favoritada." : "Mensagem tirada das favoritas.") : `Mensagem ${starred ? "favoritada" : "desfavoritada"} só neste computador. O celular não confirmou.`);
      } catch (e) {
        setMessages((list) => list && list.map((x) => (x.id === m.id ? { ...x, starred: m.starred } : x)));
        notify("error", `Não foi possível ${starred ? "favoritar" : "desfavoritar"}. ${(e as Error).message}`);
      }
    },
    [chat.jid, notify],
  );
  const pin = useCallback(
    async (m: Message, seconds: number | null) => {
      try {
        onChat(await api.pin(chat.jid, m.id, seconds));
        notify("success", seconds ? "Mensagem fixada para todos." : "Mensagem desafixada.");
      } catch (e) {
        notify("error", `Não foi possível ${seconds ? "fixar" : "desafixar"}. ${(e as Error).message}`);
      }
    },
    [chat.jid, notify, onChat],
  );
  const unpin = useCallback(
    (id: string) => {
      const m = messages?.find((x) => x.id === id);
      void pin(m ?? ({ id } as Message), null);
    },
    [messages, pin],
  );
  const rich = useMemo<RichActions>(
    () => ({
      onVote: (m, options) => {
        // Otimista: o voto aparece na hora; volta se o WhatsApp recusar.
        const before = m;
        const mine = new Set(options);
        const poll = m.poll && {
          ...m.poll,
          options: m.poll.options.map((o) => {
            const was = o.mine;
            const now = mine.has(o.name);
            return { ...o, mine: now, count: o.count + (now && !was ? 1 : !now && was ? -1 : 0) };
          }),
        };
        if (poll) setMessages((list) => list && list.map((x) => (x.id === m.id ? { ...x, poll } : x)));
        api
          .vote(chat.jid, m.id, options)
          .then((updated) => updated && setMessages((list) => list && list.map((x) => (x.id === updated.id ? updated : x))))
          .catch((e: Error) => {
            setMessages((list) => list && list.map((x) => (x.id === before.id ? before : x)));
            notify("error", `Voto não enviado. ${e.message}`);
          });
      },
      onAcceptInvite: (m) => {
        api
          .acceptInvite(chat.jid, m.id)
          .then((group) => {
            notify("success", `Você entrou no grupo ${group.name}.`);
            onOpen(group);
          })
          .catch((e: Error) => notify("error", `Não foi possível entrar no grupo. ${e.message}`));
      },
    }),
    [chat.jid, notify, onOpen],
  );
  const [menuAt, setMenuAt] = useState<MenuAt | null>(null);
  const openMenu = useCallback((message: Message, x: number, y: number, from?: Point) => {
    warmCopy(message);
    setMenuAt({ message, x, y, from });
  }, []);
  const menuAlbum = useMemo(() => {
    const m = menuAt?.message;
    if (!m?.media || !messages) return null;
    for (const album of groupAlbums(messages).albums.values()) if (album.some((x) => x.id === m.id)) return album;
    return null;
  }, [menuAt, messages]);
  const closeMenu = useCallback(() => setMenuAt(null), []);
  // Durante a saída o menu ainda se desenha: guarda o álbum para a lista de itens não mudar.
  const albumKept = useRef<Message[] | null>(null);
  if (menuAt) albumKept.current = menuAlbum;
  const albumShown = menuAt ? menuAlbum : albumKept.current;
  const edit = useCallback((m: Message) => {
    setReplyTo(null);
    setEditing(m);
    setDraft(m.text);
    requestAnimationFrame(() => composer.current?.focus());
  }, []);
  // Ao sair da edição, volta o rascunho que estava no campo antes dela.
  const cancelEdit = () => {
    setEditing(null);
    setDraft(drafts.get(chat.jid));
  };

  // "digitando" do contato: assina ao abrir a conversa e limpa sozinho se o aviso de parada não vier.
  useEffect(() => {
    if (connected) api.watch(chat.jid).catch(() => undefined);
  }, [chat.jid, connected]);
  useEffect(() => {
    let timer = 0;
    setPresence(null);
    const onPresence = (e: Event) => {
      const p = (e as CustomEvent<{ jid: string } & Presence>).detail;
      if (p.jid !== chat.jid) return;
      // "visto por último" só vem no aviso de offline; guarda o último conhecido enquanto o contato digita.
      setPresence((prev) => ({ state: p.state, lastSeen: p.lastSeen ?? prev?.lastSeen ?? null }));
      window.clearTimeout(timer);
      // Digitando/gravando sem aviso de parada: volta para "online" depois de um tempo.
      if (p.state === "composing" || p.state === "recording") timer = window.setTimeout(() => setPresence((prev) => (prev ? { ...prev, state: "available" } : null)), 25_000);
    };
    window.addEventListener("inbox:presence", onPresence);
    return () => {
      window.removeEventListener("inbox:presence", onPresence);
      window.clearTimeout(timer);
    };
  }, [chat.jid]);

  // Meu "digitando": no máximo um aviso a cada 8 s; para depois de 4 s sem digitar.
  const typingAt = useRef(0);
  const typingStop = useRef(0);
  const stopTyping = useCallback(() => {
    window.clearTimeout(typingStop.current);
    if (!typingAt.current) return;
    typingAt.current = 0;
    api.typing(chat.jid, "paused").catch(() => undefined);
  }, [chat.jid]);
  const noteTyping = () => {
    if (!sendTyping || !connected) return;
    if (Date.now() - typingAt.current > 8000) {
      typingAt.current = Date.now();
      api.typing(chat.jid, "composing").catch(() => undefined);
    }
    window.clearTimeout(typingStop.current);
    typingStop.current = window.setTimeout(stopTyping, 4000);
  };
  useEffect(() => stopTyping, [stopTyping]);
  const showAuthor = useCallback(
    (jid: string, name: string) => openProfile({ jid, name, phone: jid.endsWith("@s.whatsapp.net") ? jid.split("@")[0] : null, isGroup: false }),
    [openProfile],
  );
  // ---- busca na conversa (Ctrl+F): o servidor procura no histórico inteiro (índice sem acento)
  const [findOpen, setFindOpen] = useState(false);
  const [findQuery, setFindQuery] = useState("");
  const [findIndex, setFindIndex] = useState(0);
  const [findHits, setFindHits] = useState<string[]>([]);
  const [findLoading, setFindLoading] = useState(false);
  const findInput = useRef<HTMLInputElement>(null);
  // Veio da busca geral: abre a pesquisa da conversa com o mesmo termo, posicionada no resultado clicado.
  const findTarget = useRef<string | null>(null);
  const findHitsRef = useRef<string[]>([]);
  findHitsRef.current = findHits;
  useEffect(() => {
    if (!focus?.query) return;
    setFindOpen(true);
    // Mesmo termo já pesquisado (outro resultado da mesma conversa): só muda a posição.
    const at = findHitsRef.current.indexOf(focus.id);
    if (at >= 0) return setFindIndex(at);
    findTarget.current = focus.id;
    setFindQuery(focus.query);
  }, [focus]);
  useEffect(() => {
    const q = findQuery.trim();
    setFindIndex(0);
    if (!q || !findOpen) {
      setFindHits([]);
      setFindLoading(false);
      return;
    }
    let alive = true;
    setFindLoading(true);
    const timer = window.setTimeout(() => {
      api
        .searchInChat(chat.jid, q)
        .then((hits) => {
          if (!alive) return;
          const ids = hits.map((h) => h.id); // mais recente primeiro, como no WhatsApp
          const at = findTarget.current ? ids.indexOf(findTarget.current) : -1;
          findTarget.current = null;
          setFindIndex(Math.max(at, 0));
          setFindHits(ids);
        })
        .catch((e: Error) => alive && notify("error", `Busca não concluída. ${e.message}`))
        .finally(() => alive && setFindLoading(false));
    }, 250);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [findQuery, findOpen, chat.jid, notify]);
  const hitId = findOpen ? (findHits[Math.min(findIndex, findHits.length - 1)] ?? null) : null;
  // Termo pesquisado marcado no texto das mensagens carregadas (CSS Custom Highlight, sem mexer no DOM).
  useEffect(() => {
    const q = findOpen ? findQuery.trim() : "";
    const el = scroller.current;
    if (!q || !el) return;
    const ranges = termRanges(el, q);
    if (!ranges.length || typeof Highlight === "undefined" || !CSS.highlights) return;
    CSS.highlights.set("chat-find", new Highlight(...ranges));
    return () => void CSS.highlights.delete("chat-find");
  }, [findOpen, findQuery, messages]);
  useEffect(() => {
    if (!hitId) return;
    const row = scroller.current?.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(hitId)}"]`);
    if (row) {
      centerRow(scroller.current!, row);
      return;
    }
    // Resultado fora do que está carregado: recarrega a conversa em volta dele.
    openAround(hitId).catch((e: Error) => notify("error", `Não foi possível abrir a mensagem. ${e.message}`));
  }, [hitId, openAround, notify]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        setFindOpen(true);
        requestAnimationFrame(() => findInput.current?.select());
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  const closeFind = () => {
    setFindOpen(false);
    setFindQuery("");
  };
  const stepFind = (dir: 1 | -1) => {
    if (!findHits.length) return;
    setFindIndex((i) => (Math.min(i, findHits.length - 1) + dir + findHits.length) % findHits.length);
  };
  const jump = useCallback(
    (id: string) => {
      const row = scroller.current?.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(id)}"]`);
      // Fora do que está carregado: recarrega em volta dela (o useLayoutEffect rola e destaca).
      if (!row) return void openAround(id).catch(() => notify("error", "Não foi possível abrir essa mensagem. Ela pode não estar salva neste computador."));
      centerRow(scroller.current!, row);
      flashRow(id, "message-row--flash");
    },
    [notify, flashRow, openAround],
  );
  const confirmDelete = async (mode: "everyone" | "me") => {
    if (!deleting) return;
    const target = deleting;
    const index = messages?.findIndex((x) => x.id === target.id) ?? -1;
    setDeleting(null);
    if (replyTo?.id === target.id) setReplyTo(null);
    if (mode === "me") setMessages((list) => list && list.filter((x) => x.id !== target.id));
    else replaceMessage({ ...target, deleted: true });
    try {
      const { chat: updated, synced } = await api.deleteMessage(chat.jid, target.id, mode);
      onChat(updated);
      if (!synced) notify("error", "Mensagem apagada neste computador. O celular não confirmou; apague lá também se precisar.");
    } catch (e) {
      setMessages((list) => {
        if (!list) return list;
        if (mode === "everyone") return list.map((x) => (x.id === target.id ? target : x));
        if (list.some((x) => x.id === target.id)) return list;
        const at = index < 0 ? list.length : Math.min(index, list.length);
        return [...list.slice(0, at), target, ...list.slice(at)];
      });
      notify("error", `Mensagem não apagada. ${(e as Error).message}`);
    }
  };

  const change = async (patch: ChatPatch) => {
    const before = chat;
    onChat({ ...chat, ...patch, ...("label" in patch ? { labelSource: patch.label ? "manual" : null } : {}) });
    try {
      onChat(await api.update(chat.jid, patch));
    } catch (e) {
      onChat(before);
      notify("error", `Não foi possível atualizar a conversa. ${(e as Error).message}`);
    }
  };

  const classify = async () => {
    setClassifying(true);
    try {
      const updated = await api.classify(chat.jid);
      onChat(updated);
      notify("success", `Conversa classificada como ${updated.ai?.label ?? "—"}.`);
    } catch (e) {
      notify("error", (e as Error).message);
    } finally {
      setClassifying(false);
    }
  };

  return (
    <section
      className={`chat-pane${dragging ? " chat-pane--drop" : ""}`}
      data-locked={chat.locked || undefined}
      aria-label={`Conversa com ${chat.name}`}
      onDragOver={(e) => {
        if (!connected || !hasFiles(e.dataTransfer)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "copy";
        setDragging(true);
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDragging(false);
      }}
      onDrop={(e) => {
        if (!e.dataTransfer.files.length) return;
        e.preventDefault();
        setDragging(false);
        addFiles(e.dataTransfer.files);
        desktop()?.focusWindow?.();
      }}
    >
      {dragging && (
        <div className="drop-hint" aria-hidden>
          <Paperclip size={24} />
          <span>Solte para anexar</span>
          <span className="drop-hint__to">em {chat.name}</span>
        </div>
      )}
      <header className="chat-pane__header">
        <div className="chat-pane__title">
          <Button variant="ghost" className="chat-pane__back" aria-label="Voltar para a lista" data-spring="back" icon={<ArrowLeft size={18} aria-hidden />} onClick={onBack} />
          <button
            type="button"
            className="chat-pane__who"
            aria-pressed={side === "profile" && profileTarget?.jid === chat.jid}
            title={chat.isGroup ? "Ver dados do grupo" : "Ver perfil do contato"}
            onClick={() =>
              side === "profile" && profileTarget?.jid === chat.jid
                ? setSide(null)
                : openProfile({ jid: chat.jid, name: chat.name, phone: chat.phone, isGroup: chat.isGroup })
            }
          >
            <Avatar jid={chat.jid} name={chat.name} />
            <span className="chat-pane__name" ref={whoEl}>
              <span key={chat.name} className="heading-card name-swap" role="heading" aria-level={2}>
                {chat.name}
              </span>
              {presenceText ? (
                <span className={`hint${presenceText.live ? " chat-pane__presence" : ""}`} role="status">
                  {presenceText.text}
                </span>
              ) : (
                <>
                  {chat.phone && <span className="hint">+{chat.phone}</span>}
                  {chat.isGroup && <span className="hint">Grupo · ver participantes</span>}
                  {chat.ephemeral && (
                    <span className="hint chat-pane__ephemeral" title="Mensagens temporárias ligadas. Mude no perfil da conversa.">
                      <Timer size={12} aria-hidden /> Temporárias: {ephemeralLabel(chat.ephemeral)}
                    </span>
                  )}
                </>
              )}
            </span>
          </button>
        </div>
        <div className="chat-pane__tools">
          <ClassificationBar
            chat={chat}
            labels={labels}
            onChange={change}
            onClassify={classify}
            classifying={classifying}
            jevReady={jevReady}
            classifierName={classifierName}
          />
        </div>
        {/* Ações rápidas ficam sempre na linha do perfil, mesmo quando a classificação desce. */}
        <div className="chat-pane__actions">
          <CallButton jid={chat.jid} />
          <VideoCallButton jid={chat.jid} />
          {!chat.isGroup && chat.phone && !chat.saved && (
            <Button
              variant="ghost"
              size="compact"
              aria-label="Salvar contato"
              title={connected ? "Salvar contato" : "Conecte o WhatsApp para salvar."}
              icon={<UserRoundPlus size={16} aria-hidden />}
              disabled={!connected}
              onClick={() => onContact({ phone: `+${chat.phone}`, name: chat.name.startsWith("+") ? "" : chat.name })}
            />
          )}
          <Button
            variant="secondary"
            size="compact"
            className={`chat-pane__notes-toggle${chat.note || chat.reminderAt !== null ? " has-content" : ""}`}
            aria-pressed={notesOpen}
            aria-label={chat.note || chat.reminderAt !== null ? "Notas e lembretes (com conteúdo)" : "Notas e lembretes"}
            title="Notas e lembretes"
            icon={<StickyNote size={16} aria-hidden />}
            onClick={() => setSide((v) => (v === "notes" ? null : "notes"))}
          >
            <span className="chat-pane__notes-label">Notas</span>
            {chat.reminderAt !== null && <AlarmClock size={14} aria-hidden className="chat-pane__notes-alarm" />}
          </Button>
          <Button
            variant="ghost"
            size="compact"
            aria-pressed={findOpen}
            aria-label="Pesquisar na conversa (Ctrl+F)"
            title="Pesquisar na conversa (Ctrl+F)"
            icon={<Search size={16} aria-hidden />}
            onClick={() => (findOpen ? closeFind() : (setFindOpen(true), requestAnimationFrame(() => findInput.current?.focus())))}
          />
        </div>
      </header>
      {findOpen && (
        <div className="chat-find" role="search">
          <SearchBox
            ref={findInput}
            size="compact"
            className="chat-find__box"
            aria-label="Pesquisar nesta conversa"
            placeholder="Pesquisar nesta conversa"
            value={findQuery}
            autoFocus
            onChange={setFindQuery}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                stepFind(e.shiftKey ? -1 : 1);
              } else if (e.key === "Escape") {
                // 1º Esc limpa o texto (SearchBox); com o campo vazio, fecha a barra.
                e.stopPropagation();
                if (!e.defaultPrevented) {
                  e.preventDefault();
                  closeFind();
                }
              }
            }}
          />
          <span className="chat-find__count" role="status" aria-live="polite">
            {findQuery.trim() ? (findLoading ? "Buscando…" : findHits.length ? `${Math.min(findIndex, findHits.length - 1) + 1} de ${findHits.length}` : "Nenhum resultado") : ""}
          </span>
          <div className="chat-find__nav">
            <Button variant="ghost" size="compact" aria-label="Resultado anterior" title="Anterior (Enter)" icon={<ChevronUp size={16} aria-hidden />} disabled={findHits.length < 2} onClick={() => stepFind(1)} />
            <Button variant="ghost" size="compact" aria-label="Próximo resultado" title="Próximo (Shift+Enter)" icon={<ChevronDown size={16} aria-hidden />} disabled={findHits.length < 2} onClick={() => stepFind(-1)} />
            <Button variant="ghost" size="compact" aria-label="Fechar pesquisa" title="Fechar (Esc)" icon={<X size={16} aria-hidden />} onClick={closeFind} />
          </div>
        </div>
      )}
      <PinnedBar key={chat.jid} chat={chat} canAct={connected} onJump={jump} onUnpin={unpin} />
      <div className="chat-pane__body">
      <div
        className="messages"
        ref={scroller}
        aria-live="polite"
        aria-busy={messages === null}
        // Só acompanha o fim quem já está lá: votar, reagir ou favoritar lá em cima não pode rolar a conversa.
        onScroll={(e) => {
          const el = e.currentTarget;
          const below = belowView(el);
          stickToBottom.current = below < 120;
          setAwayFromBottom(below > 300 || !atLatest.current);
          if (stickToBottom.current && atLatest.current) setNewBelow(0);
          // Perto do topo, já busca as anteriores (o botão "Carregar mensagens anteriores" fica de reserva).
          if (el.scrollTop < 600 && hasMore && messages !== null) void loadMore();
        }}
      >
        {messages === null ? (
          <div className="messages__loading">
            <LoaderCircle className="spin" size={24} aria-hidden />
            <span>Carregando mensagens…</span>
          </div>
        ) : messages.length === 0 ? (
          <div className="empty">
            <MessageSquareText size={36} aria-hidden />
            <p className="empty__title">Sem mensagens salvas</p>
            <p className="hint">As próximas mensagens desta conversa aparecem aqui.</p>
          </div>
        ) : (
          <Messages
            messages={messages}
            isGroup={chat.isGroup}
            hasMore={hasMore}
            onMore={loadMore}
            loadingMore={loadingMore}
            onPhone={connected ? askPhone : null}
            askingPhone={askingPhone}
            chatName={chat.name}
            canAct={connected}
            targetId={editing?.id ?? replyTo?.id ?? null}
            hitId={hitId}
            onReply={reply}
            onDelete={askDelete}
            onCopy={copy}
            onAuthor={showAuthor}
            onJump={jump}
            onReact={react}
            onForward={forward}
            onEdit={edit}
            onRetry={retry}
            onDiscard={discard}
            onMenu={openMenu}
            rich={rich}
            selected={selected}
            onToggleSelect={toggleSelect}
            onOpenContact={openContact}
            onSaveContact={onContact}
            onCopyText={copyText}
            unreadMark={unreadMark}
            mentionNames={mentionNames}
            autoTranslate={chat.autoTranslate}
          />
        )}
        {jumpShown && (
          <div className="messages__jump" {...exitAttrs(jumpClosing)}>
            <button
              type="button"
              className="jump-end"
              aria-label={newBelow ? `Ir para a última mensagem, ${newBelow} ${newBelow === 1 ? "nova" : "novas"}` : "Ir para a última mensagem"}
              title="Ir para a última mensagem"
              onClick={() => void jumpToEnd()}
            >
              <ChevronDown size={20} aria-hidden />
              {newBelow > 0 && <RollingCount value={newBelow > 99 ? "99+" : newBelow} className="count" />}
            </button>
          </div>
        )}
      </div>
      <Exit value={notesOpen ? "notes" : side === "profile" && profileTarget ? "profile" : null}>
        {(kind) =>
          kind === "notes" ? (
            <NotesPanel chat={chat} onChat={onChat} notify={notify} onClose={() => setSide(null)} />
          ) : (
            profileTarget && <ProfilePanel target={profileTarget} chat={chat} connected={connected} onChat={onChat} onContact={onContact} notify={notify} onClose={() => setSide(null)} />
          )
        }
      </Exit>
      </div>
      <Exit value={menuAt}>
        {(at) => (
        <MessageMenu
          at={at}
          canAct={connected}
          hasText={!at.message.deleted && !!captionOf(at.message, splitAuthor(at.message, chat.isGroup).body)}
          canTranslate={!chat.locked && canTranslateNow(at.message)}
          album={albumShown}
          author={
            chat.isGroup && !at.message.fromMe && at.message.sender
              ? { jid: at.message.sender, name: splitAuthor(at.message, true).author ?? "participante" }
              : null
          }
          pinned={chat.pins.some((p) => p.id === at.message.id && p.until > Date.now())}
          // A resposta em particular sai da pasta, e a mensagem citada fica trancada nela.
          canPrivateReply={chat.isGroup && !chat.locked && !at.message.fromMe && !!at.message.sender}
          actions={{ onReply: reply, onReact: react, onCopy: copy, onCopyMedia: copyFile, onCopyFiles: copyFiles, onView: viewMedia, onEditImage: (m) => void editImage(m), onForward: forward, onEdit: edit, onDelete: askDelete, onAuthor: showAuthor, onStar: (m) => void star(m), onPin: (m, seconds) => void pin(m, seconds), onPrivateReply, onSelect: startSelect, onInfo: setInfoFor, onSticker: (m) => void stickerFromMessage(m), onTranslate: (m) => void translateNow(m) }}
          onClose={closeMenu}
        />
        )}
      </Exit>
      {imageEditing && (
        <ImageEditor
          key={imageEditing.seq}
          file={imageEditing.file}
          onClose={() => setImageEditing(null)}
          onDone={(file) => {
            // Sem alteração o editor devolve o arquivo original: na bandeja não há o que trocar.
            if (imageEditing.attachmentId == null) addFiles([file]);
            else if (file !== imageEditing.file) replaceAttachment(imageEditing.attachmentId, file);
            setImageEditing(null);
          }}
        />
      )}
      <Exit value={forwarding}>
        {(list) => (
          <ForwardDialog
            messages={list}
            onClose={() => setForwarding(null)}
            onDone={(to) => {
              const n = list.length;
              setForwarding(null);
              setSelected(null);
              const names = to.map((c) => c.name).join(", ");
              notify("success", n === 1 ? `Mensagem encaminhada para ${names}.` : `${n} mensagens encaminhadas para ${names}.`);
            }}
          />
        )}
      </Exit>
      <Exit value={pickingContact}>
        {() => (
          <ContactPicker
            to={chat}
            onClose={() => setPickingContact(false)}
            onDone={(n) => {
              setPickingContact(false);
              notify("success", n === 1 ? "Contato enviado." : `${n} contatos enviados.`);
            }}
          />
        )}
      </Exit>
      <Exit value={composeDialog}>
        {(kind) =>
          kind === "poll" ? (
            <PollDialog onClose={() => setComposeDialog(null)} onSend={async (poll) => onChat(await api.sendPoll(chat.jid, poll))} />
          ) : kind === "location" ? (
            <LocationDialog onClose={() => setComposeDialog(null)} onSend={async (place) => onChat(await api.sendLocation(chat.jid, place))} />
          ) : kind === "sticker" ? (
            <StickerDialog onClose={() => setComposeDialog(null)} onSend={async (from) => onChat(await api.sendSticker(chat.jid, from))} />
          ) : (
            <CameraDialog
              onClose={() => setComposeDialog(null)}
              onDone={(file) => {
                // A foto passa pelo editor (cortar, desenhar) e cai na bandeja, como "Editar e enviar".
                setComposeDialog(null);
                setImageEditing({ file, attachmentId: null, seq: Date.now() });
              }}
            />
          )
        }
      </Exit>
      {deleting && <DeleteDialog message={deleting} busy={false} onCancel={() => setDeleting(null)} onConfirm={(mode) => void confirmDelete(mode)} />}
      <Exit value={infoFor}>{(m) => <MessageInfoDialog m={m} isGroup={chat.isGroup} onClose={() => setInfoFor(null)} />}</Exit>
      <Exit value={selected ? true : null}>
        {() => (
          <SelectionBar
            count={selectedMessages.length}
            canForward={connected}
            onCopy={copySelected}
            onForward={() => setForwarding(selectedMessages)}
            onCancel={() => setSelected(null)}
          />
        )}
      </Exit>
      <form
        className="composer"
        style={selected ? { display: "none" } : undefined}
        onSubmit={(e) => {
          e.preventDefault();
          void send();
        }}
      >
        <label className="sr-only" htmlFor="composer-text">
          Mensagem
        </label>
        <Exit value={showQuick}>{() => <QuickReplyMenu items={quickItems} active={quickActive} onPick={pickQuick} onHover={setQuickActive} />}</Exit>
        {showMention && <MentionMenu items={mentionItems} active={mentionActive} onPick={pickMention} onHover={setMentionActive} />}
        {showEmoji && <EmojiShortcutMenu items={emojiItems} active={emojiActive} onPick={pickEmoji} onHover={setEmojiActive} />}
        {editing && <EditBar key={editing.id} message={editing} onCancel={cancelEdit} />}
        {chat.pendingDraft && !editing && (
          <PendingDraftBar key={chat.pendingDraft.createdAt} draft={chat.pendingDraft} busy={pendingBusy} onSend={() => void sendPending()} onEdit={() => void editPending()} onDiscard={() => void discardPending()} />
        )}
        <Exit key={`reply-${replySent}-${editing?.id ?? ""}`} value={replyBar}>
          {({ message, from }) => (
            <>
              <ReplyBar
                key={message.id}
                message={message}
                isGroup={from ? from.isGroup : chat.isGroup}
                chatName={from ? from.name : chat.name}
                onCancel={() => {
                  setReplyTo(null);
                  setReplyFrom(null);
                }}
              />
              {from && <ReplyOrigin name={from.name} />}
            </>
          )}
        </Exit>
        <Exit key={`tray-${traySent}`} value={attachments.length > 0 ? true : null}>
          {() => (
            <AttachmentTray items={attachments} onRemove={removeAttachment} onEdit={(a) => setImageEditing({ file: a.file, attachmentId: a.id, seq: Date.now() })} onSticker={(a, on) => void stickerAttachment(a, on)} disabled={sending} viewOnce={viewOnce} onViewOnce={setViewOnce} />
          )}
        </Exit>
        <input
          ref={fileInput}
          type="file"
          multiple
          hidden
          onChange={(e) => {
            if (e.target.files) addFiles(e.target.files);
            e.target.value = "";
          }}
        />
        <Exit value={recorder.recording ? true : null}>
          {() => (
            <RecordingBar
              recorder={recorder}
              onError={(text) => notify("error", text)}
              onTranscript={(text) => {
                // A gravação vira texto: descarta o áudio e põe o texto no campo, para revisar e enviar.
                recorder.cancel();
                setDraft((d) => (d.trim() ? `${d.trimEnd()} ${text}` : text));
              }}
            />
          )}
        </Exit>
        {!recorder.recording && (
          <>
        <EmojiButton disabled={!connected} onPick={insertEmoji} onClose={() => composer.current?.focus()} />
        <Menu
          align="start"
          trigger={(t) => (
            <Button {...t} variant="ghost" aria-label="Anexar arquivo, foto da câmera, contato, enquete, localização ou figurinha" title="Anexar (arquivo, câmera, contato, enquete, localização ou figurinha)" disabled={!connected || sending} icon={<Plus size={18} aria-hidden />} />
          )}
          actions={[
            { id: "file", label: "Arquivo", icon: <Paperclip size={16} aria-hidden />, onSelect: () => fileInput.current?.click() },
            { id: "camera", label: "Câmera", icon: <Camera size={16} aria-hidden />, onSelect: () => setComposeDialog("camera") },
            { id: "contact", label: "Contato", icon: <Contact size={16} aria-hidden />, onSelect: () => setPickingContact(true) },
            { id: "poll", label: "Enquete", icon: <ListChecks size={16} aria-hidden />, onSelect: () => setComposeDialog("poll") },
            { id: "location", label: "Localização", icon: <MapPin size={16} aria-hidden />, onSelect: () => setComposeDialog("location") },
            { id: "sticker", label: "Figurinha", icon: <Sticker size={16} aria-hidden />, onSelect: () => setComposeDialog("sticker") },
          ]}
        />
        <Button
          variant="ghost"
          aria-label="Respostas rápidas"
          title={quickReplies.length ? "Respostas rápidas (ou digite / no começo)" : "Cadastre respostas rápidas em Configurações"}
          disabled={!connected || !quickReplies.length}
          aria-expanded={showQuick}
          onClick={() => setQuickOpen((v) => !v)}
          icon={<Zap size={18} aria-hidden />}
        />
        {!chat.locked && <Button
          variant="ghost"
          aria-label={aiReady ? `${draft.trim() ? "Revisar texto" : "Sugerir resposta"} com a ${aiName(ai)}` : "Ativar a IA"}
          title={aiReady ? `${draft.trim() ? "Corrigir e formalizar o texto" : "Sugerir resposta"} (${aiName(ai)}, revise antes de enviar)` : "Ativar a IA para sugerir respostas"}
          disabled={drafting || !connected}
          aria-busy={drafting || undefined}
          onClick={() => (aiReady ? void suggest() : onSetupAi())}
          icon={drafting ? <LoaderCircle className="spin" size={18} aria-hidden /> : <WandSparkles size={18} aria-hidden />}
        />}
        {aiReady && !chat.locked && <AiQuickPicker onMore={onSetupAi} />}
        <div className="composer__field">
        <div className="composer__mirror" ref={mirror} aria-hidden>
          <WaLive text={draft} />
        </div>
        <textarea
          ref={composer}
          id="composer-text"
          rows={1}
          role="combobox"
          aria-expanded={showQuick || showMention || showEmoji}
          aria-controls={showQuick ? "quick-menu" : showMention ? "mention-menu" : showEmoji ? "emoji-menu" : undefined}
          aria-activedescendant={showQuick ? `quick-${quickItems[quickActive]?.shortcut}` : showMention ? `mention-${mentionActive}` : showEmoji ? `emoji-${emojiActive}` : undefined}
          aria-autocomplete="list"
          value={draft}
          disabled={!connected}
          placeholder={
            !connected
              ? "Conecte o WhatsApp para responder."
              : attachments.length
                ? "Legenda (opcional). Enter envia."
                : chat.isGroup
                  ? "Escreva uma mensagem. @ menciona, / respostas rápidas."
                  : "Escreva uma mensagem. Enter envia, Shift+Enter quebra linha."
          }
          onChange={(e) => {
            const el = e.target;
            const at = el.selectionStart ?? el.value.length;
            // Emoticon digitado (":-)", "<3", "(y)") vira emoji na hora, como no WhatsApp Web.
            const swap = (e.nativeEvent as InputEvent).inputType === "insertText" ? convertEmoticon(el.value, at) : null;
            emoticonSwap.current = swap?.swap ?? null;
            setDraft(swap?.text ?? el.value);
            setCaret(swap?.swap.caret ?? at);
            if (swap) requestAnimationFrame(() => el.setSelectionRange(swap.swap.caret, swap.swap.caret));
            noteTyping();
          }}
          onSelect={(e) => setCaret(e.currentTarget.selectionStart ?? 0)}
          onScroll={(e) => {
            if (mirror.current) mirror.current.scrollTop = e.currentTarget.scrollTop;
          }}
          onPaste={(e) => {
            const files = [...e.clipboardData.files];
            if (!files.length) return;
            e.preventDefault();
            addFiles(files);
          }}
          onKeyDown={(e) => {
            const swap = emoticonSwap.current;
            if (swap && e.key === "Backspace" && e.currentTarget.selectionStart === swap.caret && e.currentTarget.selectionEnd === swap.caret) {
              const undo = undoEmoticon(draft, swap);
              emoticonSwap.current = null;
              if (undo) {
                e.preventDefault();
                const el = e.currentTarget;
                setDraft(undo.text);
                setCaret(undo.caret);
                requestAnimationFrame(() => el.setSelectionRange(undo.caret, undo.caret));
                return;
              }
            }
            const marker = formatShortcut(e);
            if (marker) {
              e.preventDefault();
              const el = e.currentTarget;
              const next = toggleWa(draft, el.selectionStart, el.selectionEnd, marker);
              setDraft(next.text);
              requestAnimationFrame(() => el.setSelectionRange(next.start, next.end));
              return;
            }
            if (showMention) {
              if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                e.preventDefault();
                const step = e.key === "ArrowDown" ? 1 : -1;
                setMentionActive((i) => (i + step + mentionItems.length) % mentionItems.length);
                return;
              }
              if (e.key === "Enter" || e.key === "Tab") {
                e.preventDefault();
                pickMention(mentionItems[mentionActive] ?? mentionItems[0]);
                return;
              }
              if (e.key === "Escape") {
                e.preventDefault();
                setMentionClosed(true);
                return;
              }
            }
            if (showEmoji) {
              if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                e.preventDefault();
                const step = e.key === "ArrowDown" ? 1 : -1;
                setEmojiActive((i) => (i + step + emojiItems.length) % emojiItems.length);
                return;
              }
              if (e.key === "Enter" || e.key === "Tab") {
                e.preventDefault();
                pickEmoji(emojiItems[emojiActive] ?? emojiItems[0]);
                return;
              }
              if (e.key === "Escape") {
                e.preventDefault();
                setEmojiClosed(true);
                return;
              }
            }
            if (e.key === "Escape" && (replyTo || editing) && !showQuick) {
              e.preventDefault();
              if (editing) cancelEdit();
              setReplyTo(null);
              return;
            }
            if (showQuick) {
              if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                e.preventDefault();
                const step = e.key === "ArrowDown" ? 1 : -1;
                setQuickActive((i) => (i + step + quickItems.length) % quickItems.length);
                return;
              }
              if (e.key === "Enter" || e.key === "Tab") {
                e.preventDefault();
                pickQuick(quickItems[quickActive]);
                return;
              }
              if (e.key === "Escape") {
                e.preventDefault();
                setQuickOpen(false);
                if (query !== null) setDraft("");
                return;
              }
            }
            if (e.key === "Tab" && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey && canTranslateDraft) {
              e.preventDefault();
              void translateDraft();
              return;
            }
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void send();
            }
          }}
        />
        {canTranslateDraft && translateCfg && (
          <button type="button" className="translate-hint" tabIndex={-1} disabled={translating} aria-live="polite" onMouseDown={(e) => e.preventDefault()} onClick={() => void translateDraft()}>
            {translating ? "Traduzindo…" : `Tab · traduzir para ${translateCfg.languages[translateTarget!] ?? translateTarget}`}
          </button>
        )}
        </div>
          </>
        )}
        {showSend ? (
          <Button
            ref={actionEl}
            variant="primary"
            type={recorder.recording ? "button" : "submit"}
            onClick={recorder.recording ? () => void sendVoice() : undefined}
            disabled={!connected || sending}
            loading={sending}
            icon={<SendHorizontal ref={iconEl} size={18} aria-hidden />}
          >
            <span className="composer__label">Enviar</span>
          </Button>
        ) : (
          <Button ref={actionEl} variant="primary" className="composer__mic" disabled={!connected} aria-label="Gravar mensagem de voz" title="Gravar mensagem de voz" icon={<Mic ref={iconEl} size={18} aria-hidden />} onClick={() => void recorder.start()} />
        )}
      </form>
      {chat.aiUsage.calls > 0 && (
        <p className="ai-usage-line" title="Tokens e custo estimado de toda a IA usada nesta conversa (classificação, rascunho e resumo)">
          IA nesta conversa: {formatTokens(chat.aiUsage.tokens)} · ≈ {formatBrl(chat.aiUsage.costUsd * usdBrl)}
        </p>
      )}
    </section>
  );
}

/** Aviso sob a barra de resposta em particular; entra e sai junto com ela. */
function ReplyOrigin({ name }: { name: string }) {
  return <p className="hint reply-origin" {...exitAttrs(useClosing())}>Resposta em particular a uma mensagem de {name}</p>;
}

/** Atalhos do WhatsApp Desktop: Ctrl+B negrito, Ctrl+I itálico, Ctrl+Shift+X tachado, Ctrl+Shift+M monoespaçado. */
function formatShortcut(e: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean; key: string }): string | null {
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return null;
  const k = e.key.toLowerCase();
  if (!e.shiftKey) return k === "b" ? "*" : k === "i" ? "_" : null;
  return k === "x" ? "~" : k === "m" ? "```" : null;
}

function App() {
  const [state, setState] = useState<AppState | null>(null);
  useEffect(() => publishTranslateConfig(state?.translate), [state?.translate]);
  const [chats, setChats] = useState<Map<string, Chat>>(new Map());
  const [loaded, setLoaded] = useState(false);
  // Depois do bloqueio o app é montado de novo: volta na conversa em que estava.
  const [selected, setSelected] = useState<string | null>(resume.jid);
  // Trancada não volta sozinha: remontar o app fecha a pasta.
  resume.jid = selected && chats.get(selected)?.locked ? null : selected;
  const [focus, setFocus] = useState<{ id: string; seq: number; query?: string } | null>(null);
  const [privateReply, setPrivateReply] = useState<PrivateReply | null>(null);
  const [dialog, setDialog] = useState<"new-group" | "starred" | null>(null);
  const [contactsOpen, setContactsOpen] = useState(false);
  const [callsOpen, setCallsOpen] = useState(false);
  const hasCallHistory = useHasCallHistory();
  const [contactTarget, setContactTarget] = useState<ContactTarget | null>(null);
  const [incoming, setIncoming] = useState<IncomingFiles | null>(null);
  const clearIncoming = useCallback(() => setIncoming(null), []);
  const fileDrag = useFileDrag();
  const springTo = useSpringLoad(fileDrag);
  // O painel de vídeo nasce mais abaixo (depende da chamada): quem abre uma conversa o tira da frente por aqui.
  const revealVideo = useRef<() => void>(() => undefined);
  // Conversas trancadas: null = servidor sem o recurso. A pasta vale só nesta página e enquanto o servidor concordar.
  const [locked, setLocked] = useState<LockedStatus | null>(null);
  const [folderOpen, setFolderOpen] = useState(false);
  const folderRef = useRef(false);
  /** Aberta no servidor até ele confirmar que fechou; a tela já pode ter saído dela. */
  const serverOpen = useRef(false);
  /** Diálogo do código aberto; `lock`: conversa a trancar assim que o código for definido. */
  const [codeFor, setCodeFor] = useState<{ define: boolean; lock?: Chat } | null>(null);
  const chatsRef = useRef(chats);
  chatsRef.current = chats;
  const selectedRef = useRef<string | null>(null);
  selectedRef.current = selected;
  const { toasts, push, dismiss, clear: clearToasts } = useToasts();
  /** Tira as trancadas desta página. */
  const leaveFolder = useCallback(() => {
    if (!folderRef.current) return;
    folderRef.current = false;
    setFolderOpen(false);
    const open = selectedRef.current;
    if (open && chatsRef.current.get(open)?.locked) setSelected(null);
    setChats((prev) => new Map([...prev].filter(([, c]) => !c.locked)));
    // Os avisos citam nomes ("Fulano arquivada").
    clearToasts();
    for (const c of chatsRef.current.values()) if (c.locked) forgetChat(c.jid);
    // A faixa de chamada relê quem mostrar.
    window.dispatchEvent(new Event("inbox:agent-sync"));
  }, [clearToasts]);
  /** Fecha no servidor; se falhar, avisa e tenta mais algumas vezes antes de deixar a decisão com a pessoa. */
  const closeOnServer = useCallback(async () => {
    let warned: number | undefined;
    for (const wait of [0, 1000, 2000, 4000]) {
      if (wait) await new Promise((r) => setTimeout(r, wait));
      // Fechada por outro caminho (bloqueio, outra página) ou aberta de novo aqui.
      if (!serverOpen.current || folderRef.current) break;
      try {
        setLocked(await api.closeLocked());
        serverOpen.current = false;
        break;
      } catch {
        warned ??= push("error", "O app ainda não confirmou que a pasta foi trancada. Tentando de novo…");
      }
    }
    if (warned !== undefined) dismiss(warned);
    if (serverOpen.current && !folderRef.current) push("error", "Não foi possível trancar a pasta no app. As conversas já saíram desta tela.", { label: "Tentar de novo", run: () => void closeOnServer() });
  }, [push, dismiss]);
  /** Sai da vista na hora, com ou sem a confirmação do servidor. */
  const closeFolder = useCallback(() => {
    if (!folderRef.current) return;
    leaveFolder();
    void closeOnServer();
  }, [leaveFolder, closeOnServer]);
  useEffect(() => {
    // Página nova começa com a pasta fechada, mesmo que a anterior tenha caído sem fechá-la.
    api.closeLocked().then(setLocked).catch(() => undefined);
    const onHide = () => {
      if (serverOpen.current) navigator.sendBeacon("/api/locked/close", new Blob(["{}"], { type: "application/json" }));
    };
    window.addEventListener("pagehide", onHide);
    return () => {
      window.removeEventListener("pagehide", onHide);
      // O bloqueio do app desmonta esta tela sem passar por `leaveFolder`.
      for (const c of chatsRef.current.values()) if (c.locked) forgetChat(c.jid);
    };
  }, []);
  const openChat = useCallback((jid: string | null) => {
    if (jid) revealVideo.current();
    // Ir para uma conversa de fora sai da pasta.
    if (jid && !chatsRef.current.get(jid)?.locked) closeFolder();
    setFocus(null);
    setPrivateReply(null);
    setSelected(jid);
  }, [closeFolder]);
  const openAt = useCallback((jid: string, id: string, query?: string) => {
    revealVideo.current();
    if (!chatsRef.current.get(jid)?.locked) closeFolder();
    setSelected(jid);
    setFocus((f) => ({ id, seq: (f?.seq ?? 0) + 1, query }));
  }, [closeFolder]);
  const visible = useRef<string[]>([]);
  const onVisible = useCallback((jids: string[]) => {
    visible.current = jids;
  }, []);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [online, setOnline] = useState(true);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const settingsUsed = useRef(false);
  if (settingsOpen) settingsUsed.current = true;
  const [settingsTab, setSettingsTab] = useState<"geral" | "ia" | "conta" | undefined>(undefined);
  const [skipConnect, setSkipConnect] = useState(resume.jid !== null);
  const lock = useLock();
  const canLock = !!lock?.status.enabled;
  const setLock = lock?.set;
  useEffect(() => {
    if (!canLock) return;
    const onKey = (e: KeyboardEvent) => {
      if (!isLockShortcut(e)) return;
      e.preventDefault();
      e.stopPropagation();
      if (!e.repeat) void api.lockNow().then(setLock, (err: Error) => push("error", err.message));
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [canLock, setLock, push]);
  const [quickReplies, setQuickReplies] = useState<QuickReply[]>([]);
  const loadQuickReplies = useCallback(() => {
    api.quickReplies().then(setQuickReplies).catch(() => undefined);
  }, []);
  useEffect(loadQuickReplies, [loadQuickReplies]);

  // Rajadas de eventos (várias mensagens chegando juntas) viram uma única atualização da lista.
  const queued = useRef(new Map<string, Chat>());
  const flushTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const upsert = useCallback((chat: Chat | null) => {
    if (!chat) return;
    queued.current.set(chat.jid, chat);
    flushTimer.current ??= setTimeout(() => {
      flushTimer.current = null;
      const batch = queued.current;
      queued.current = new Map();
      setChats((prev) => {
        const next = new Map(prev);
        for (const [jid, c] of batch) if (!c.locked || folderRef.current) next.set(jid, c);
        return next;
      });
    }, 30);
  }, []);

  /** Abre (ou cria) a conversa com um número; resolve `false` se falhar (o aviso já saiu). */
  const openPhone = useCallback(
    (phone: string): Promise<boolean> =>
      api
        .openChat({ phone })
        .then((chat) => {
          upsert(chat);
          openChat(chat.jid);
          return true;
        })
        .catch((e: Error) => {
          push("error", `Não foi possível abrir a conversa. ${e.message}`);
          return false;
        }),
    [upsert, openChat, push],
  );

  /** Abre uma conversa que pode ser nova (número, contato recebido, grupo em que entrou). */
  const openTarget = useCallback(
    (target: { phone: string } | Chat) => {
      if ("jid" in target) {
        upsert(target);
        return openChat(target.jid);
      }
      void openPhone(target.phone);
    },
    [upsert, openChat, openPhone],
  );

  /** "Responder em particular": abre a conversa com quem escreveu no grupo, já citando a mensagem. */
  const startPrivateReply = useCallback(
    (m: Message) => {
      const group = chats.get(m.chatJid);
      if (!m.sender || !group) return;
      api
        .openChat({ jid: m.sender })
        .then((chat) => {
          upsert(chat);
          openChat(chat.jid);
          setPrivateReply({ to: chat.jid, message: m, from: { jid: group.jid, name: group.name, isGroup: true } });
        })
        .catch((e: Error) => push("error", `Não foi possível abrir a conversa em particular. ${e.message}`));
    },
    [chats, upsert, openChat, push],
  );

  // Um pedido por vez: o histórico chega em vários lotes e cada um pede "reload"; os que chegam
  // durante um pedido viram um só no fim. Ao terminar, a conversa aberta relê o fim (inbox:resync).
  const reloading = useRef<"idle" | "busy" | "again">("idle");
  const reload = useCallback(() => {
    if (reloading.current !== "idle") {
      reloading.current = "again";
      return;
    }
    reloading.current = "busy";
    const lockedChats = async () => {
      if (!folderRef.current) return [];
      return api.lockedChats().catch((e: ApiError) => {
        if (e.status !== 423) throw e;
        leaveFolder(); // o servidor já a fechou (reiniciou)
        return [];
      });
    };
    Promise.all([api.chats(), lockedChats()])
      .then(([list, hidden]) => {
        queued.current.clear(); // a lista nova já traz o estado atual
        const all = folderRef.current ? [...list, ...hidden] : list;
        setChats((prev) => mergeChats(prev, all)); // conversa igual mantém o objeto: o memo não redesenha
        setLoaded(true);
        window.dispatchEvent(new Event("inbox:resync"));
      })
      .catch((e) => push("error", `Não foi possível carregar as conversas. ${e.message}`))
      .finally(() => {
        const again = reloading.current === "again";
        reloading.current = "idle";
        if (again) reloadSoon();
      });
  }, [push, leaveFolder]);
  const reloadTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const reloadRef = useRef(reload);
  reloadRef.current = reload;
  /** Rajada de "reload" (lotes do histórico, agenda, etiquetas) vira um pedido só. */
  const reloadSoon = useCallback(() => {
    reloadTimer.current ??= setTimeout(() => {
      reloadTimer.current = null;
      reloadRef.current();
    }, 300);
  }, []);

  useEffect(() => {
    reload();
    const es = new EventSource("/api/events");
    es.onopen = () => setOnline(true);
    es.onerror = () => setOnline(false);
    es.addEventListener("state", (e) => setState(JSON.parse((e as MessageEvent).data)));
    es.addEventListener("connection", (e) => {
      const connection = JSON.parse((e as MessageEvent).data) as Connection;
      setState((s) => (s ? { ...s, connection } : s));
    });
    es.addEventListener("chat", (e) => upsert(JSON.parse((e as MessageEvent).data)));
    es.addEventListener("reload", () => {
      reloadSoon();
      api.state().then(setState).catch(() => undefined);
      api.locked().then(setLocked).catch(() => undefined);
    });
    // Conversa que acabou de ser trancada (o "reload" que vem em seguida a devolve se a pasta estiver aberta aqui).
    es.addEventListener("chat-hidden", (e) => {
      const { jid } = JSON.parse((e as MessageEvent).data) as { jid: string };
      queued.current.delete(jid);
      if (selectedRef.current === jid) setSelected(null);
      setChats((prev) => new Map([...prev].filter(([key]) => key !== jid)));
      drafts.setLocked(jid, true);
      forgetChat(jid);
    });
    es.addEventListener("locked-folder", (e) => {
      if ((JSON.parse((e as MessageEvent).data) as { open: boolean }).open) return;
      serverOpen.current = false;
      leaveFolder();
    });
    es.addEventListener("ai", (e) => window.dispatchEvent(new CustomEvent("inbox:ai", { detail: JSON.parse((e as MessageEvent).data) })));
    es.addEventListener("reminder", (e) => {
      const { chat } = JSON.parse((e as MessageEvent).data) as { chat: Chat };
      if (chat.locked && !folderRef.current) return;
      upsert(chat);
      push("success", `Lembrete: ${chat.name}. A conversa voltou para Abertas.`);
    });
    es.addEventListener("message", (e) => {
      const { message, chat } = JSON.parse((e as MessageEvent).data) as { message: Message; chat: Chat };
      upsert(chat);
      window.dispatchEvent(new CustomEvent("inbox:message", { detail: message }));
    });
    es.addEventListener("audio-summary", (e) => window.dispatchEvent(new CustomEvent("inbox:audio-summary", { detail: JSON.parse((e as MessageEvent).data) })));
    es.addEventListener("audio-status", (e) => window.dispatchEvent(new CustomEvent("inbox:audio-status", { detail: JSON.parse((e as MessageEvent).data) })));
    es.addEventListener("transcript", (e) => window.dispatchEvent(new CustomEvent("inbox:transcript", { detail: JSON.parse((e as MessageEvent).data) })));
    es.addEventListener("call", (e) => window.dispatchEvent(new CustomEvent(CALL_EVENT, { detail: JSON.parse((e as MessageEvent).data) })));
    es.addEventListener("lock", (e) => window.dispatchEvent(new CustomEvent(LOCK_EVENT, { detail: JSON.parse((e as MessageEvent).data) })));
    es.addEventListener("translation", (e) => window.dispatchEvent(new CustomEvent("inbox:translation", { detail: JSON.parse((e as MessageEvent).data) })));
    es.addEventListener("presence", (e) => window.dispatchEvent(new CustomEvent("inbox:presence", { detail: JSON.parse((e as MessageEvent).data) })));
    es.addEventListener("update", (e) => {
      const { message, chat } = JSON.parse((e as MessageEvent).data) as { message: Message; chat: Chat | null };
      upsert(chat);
      window.dispatchEvent(new CustomEvent("inbox:update", { detail: message }));
    });
    es.addEventListener("remove", (e) => {
      const { chatJid, id, chat } = JSON.parse((e as MessageEvent).data) as { chatJid: string; id: string; chat: Chat | null };
      upsert(chat);
      window.dispatchEvent(new CustomEvent("inbox:remove", { detail: { chatJid, id } }));
    });
    return () => es.close();
  }, [reload, reloadSoon, upsert, leaveFolder]);

  // Volta a carregar a lista quando o servidor volta (ex.: depois de reiniciar o app).
  const wasOnline = useRef(true);
  useEffect(() => {
    if (online && !wasOnline.current) {
      reload();
      api.ai().then(publishAi).catch(() => undefined);
      api.locked().then(setLocked).catch(() => undefined);
    }
    wasOnline.current = online;
  }, [online, reload]);

  const prefs = state?.prefs;
  const useAiClassify = prefs?.useAiClassify ?? true;
  // Classificação por IA desligada: a tela ignora o palpite já salvo (etiqueta, urgência, prioridade).
  const shown = useMemo(() => (useAiClassify ? chats : withoutAi(chats)), [chats, useAiClassify]);
  const [sorted, lockedList] = useMemo(() => {
    const all = [...shown.values()].sort((a, b) => b.lastAt - a.lastAt);
    return [all.filter((c) => !c.locked), all.filter((c) => c.locked)];
  }, [shown]);
  const labels = useMemo(() => state?.labels.map((l) => l.name) ?? [], [state]);
  const current = selected ? (shown.get(selected) ?? null) : null;
  const connection: Connection = state?.connection ?? { status: "iniciando", qr: null, me: null, error: null };
  const connected = online && connection.status === "conectado";
  const videoCalls = !!prefs?.videoCalls;
  const calls = useCalls(prefs?.pushToTalk, videoCalls, prefs?.camera);
  const video = useVideoPanel(calls.supported ? calls.call : null, videoCalls);
  revealVideo.current = video.reveal;
  const videoCovers = video.covering;
  const pairing = usePairing(connection);
  // Os QRs acabam e a conexão reabre a cada poucos minutos: isso não pode tirar o formulário do número da tela.
  const typingPhone = pairing.step === "phone" && (connection.status === "reconectando" || connection.status === "iniciando");
  const showConnect = (connection.status === "qr" || typingPhone) && !skipConnect;
  // A tela de conexão não tem o painel: ali a chamada fica na faixa.
  const inVideoPanel = video.open && !showConnect;
  const inCall = calls.call !== null;
  // Erro ao ligar sem chamada na tela (409/503/500): a faixa não existe, então vai para o aviso do app.
  useEffect(() => {
    if (calls.error && !calls.call) push("error", calls.error);
  }, [calls.error, calls.call, push]);
  const callAccess = useMemo(
    () => ({ supported: calls.supported, connected, busy: inCall, video: videoCalls, start: calls.start }),
    [calls.supported, connected, inCall, videoCalls, calls.start],
  );

  // Arquivo arrastado do computador: navegar pela lista sem soltar (parar sobre conversa, aba ou
  // "Voltar" abre), rolar a lista pelas bordas e soltar direto numa conversa da lista para anexar.
  const onAppDragOver = (e: DragEvent) => {
    if (!hasFiles(e.dataTransfer)) return;
    const el = e.target instanceof Element ? e.target : null;
    dragAutoScroll(el, e.clientY);
    springTo(el?.closest<HTMLElement>("[data-spring]") ?? null);
    if (connected && el?.closest("[data-drop-jid]")) {
      e.preventDefault();
      e.dataTransfer.dropEffect = "copy";
    }
  };
  const onAppDrop = (e: DragEvent) => {
    const row = e.target instanceof Element ? e.target.closest<HTMLElement>("[data-drop-jid]") : null;
    if (e.defaultPrevented || !row || !connected || !e.dataTransfer.files.length) return;
    e.preventDefault();
    const jid = row.dataset.dropJid!;
    // Os arquivos só valem durante o evento: copiar a lista agora.
    const files = Array.from(e.dataTransfer.files);
    if (jid !== selected) openChat(jid);
    else revealVideo.current();
    setIncoming((i) => ({ jid, files, seq: (i?.seq ?? 0) + 1 }));
    desktop()?.focusWindow?.();
  };

  const refresh = useCallback(() => {
    api
      .reconnect()
      .then(setState)
      .catch((e: Error) => push("error", `Não foi possível recarregar as conversas. ${e.message}`));
  }, [push]);
  // A internet voltou: a conexão antiga pode ter morrido sem aviso; reconecta para receber o que ficou para trás.
  useEffect(() => {
    const onOnline = () => void api.reconnect().then(setState).catch(() => undefined);
    window.addEventListener("online", onOnline);
    return () => window.removeEventListener("online", onOnline);
  }, []);

  // Fim da fila offline: relê a lista uma vez (com `mergeChats`, só redesenha as conversas que mudaram)
  // e a conversa aberta (o `reload` dispara o inbox:resync).
  const syncEnd = useMemo(() => createSyncEnd(reloadSoon), [reloadSoon]);
  useEffect(() => {
    syncEnd(connection);
  }, [syncEnd, connection.status, connection.syncing]);

  useEffect(() => {
    if (connection.status !== "conectado") return;
    setSkipConnect(false);
    // Fotos que falharam offline são buscadas de novo.
    refreshAvatars();
  }, [connection.status]);

  const useStatus = prefs?.useStatus ?? true;
  const useLabels = prefs?.useLabels ?? true;
  const usePriority = prefs?.usePriority ?? true;
  const usePersona = prefs?.usePersona ?? true;
  useEffect(() => {
    const d = document.documentElement.dataset;
    const flags = { noStatus: useStatus, noLabels: useLabels, noAiClassify: useAiClassify, noPriority: usePriority, noPersona: usePersona };
    for (const [key, on] of Object.entries(flags)) {
      if (on) delete d[key];
      else d[key] = "";
    }
  }, [useStatus, useLabels, useAiClassify, usePriority, usePersona]);

  const theme = state?.prefs.theme;
  useEffect(() => {
    if (theme) applyTheme(theme);
  }, [theme]);

  const { uiStyle, accent, textSize, density, corners, reduceMotion } = prefs ?? {};
  useEffect(() => {
    if (prefs) applyAppearance(prefs);
  }, [uiStyle, accent, textSize, density, corners, reduceMotion]);

  /** Ajuste vindo da lista ou do atalho; arquivar avisa com "Desfazer", como no WhatsApp. */
  const patchChat = useCallback(
    (jid: string, patch: ChatPatch) => {
      api
        .update(jid, patch)
        .then((c) => {
          upsert(c);
          // Marcar como não lida a conversa aberta fecha a conversa (senão ela seria lida de novo na hora).
          if (patch.markedUnread && jid === selectedRef.current) openChat(null);
          if (patch.archived === undefined) return;
          push("success", `${c.name} ${patch.archived ? "arquivada" : "desarquivada"}.`, {
            label: "Desfazer",
            run: () => patchChat(jid, { archived: !patch.archived }),
          });
        })
        .catch((err) => push("error", `Não foi possível atualizar a conversa. ${(err as Error).message}`));
    },
    [upsert, push, openChat],
  );

  const lockChat = useCallback(
    (jid: string, value: boolean) =>
      void api
        .lockChat(jid, value)
        .then(() => {
          if (value) clearToasts();
          else drafts.setLocked(jid, false);
          push("success", value ? "Conversa trancada. Ela está em Trancadas." : "Conversa destrancada. Ela voltou para a lista.");
        })
        .catch((e: Error) => push("error", `Não foi possível ${value ? "trancar" : "destrancar"} a conversa. ${e.message}`)),
    [push, clearToasts],
  );
  const onCodeDone = (status: LockedStatus, code: string) => {
    setLocked(status);
    if (codeFor?.lock) lockChat(codeFor.lock.jid, true);
    else if (!status.open) {
      // Código definido ao entrar na pasta: abre com ele.
      api.openLocked(code).then(enterFolder, (e: Error) => push("error", e.message));
    } else enterFolder(status);
    setCodeFor(null);
  };
  const enterFolder = (status: LockedStatus) => {
    setLocked(status);
    serverOpen.current = true;
    // A pasta só aparece com a lista na mão: antes disso diria "Nenhuma conversa trancada".
    api.lockedChats().then(
      (list) => {
        for (const c of list) drafts.setLocked(c.jid, true);
        folderRef.current = true;
        setChats((prev) => new Map([...prev, ...list.map((c) => [c.jid, c] as const)]));
        setFolderOpen(true);
        // As fotos delas falharam enquanto a pasta estava fechada.
        refreshAvatars();
        // A chamada em curso de uma delas ganha de volta o nome e o vídeo.
        window.dispatchEvent(new Event("inbox:agent-sync"));
      },
      (e: Error) => {
        push("error", `Não foi possível abrir a pasta. ${e.message}`);
        void closeOnServer();
      },
    );
  };

  // Atalhos globais (ver ShortcutsDialog). Dentro de campos, só Ctrl+K e Ctrl+E valem.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      const typing = !!el && (el.isContentEditable || /^(input|textarea|select)$/i.test(el.tagName));
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        closeFolder();
        setSelected(null);
        // O painel de Ligações e o vídeo em janela estreita cobrem a busca: digitaria num campo escondido.
        setCallsOpen(false);
        revealVideo.current();
        requestAnimationFrame(() => document.getElementById("chat-search")?.focus());
        return;
      }
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "e") {
        e.preventDefault();
        // Com o vídeo por cima, a conversa não está à vista: os atalhos dela não agem.
        const chat = selected && !videoCovers ? chats.get(selected) : undefined;
        if (chat && !e.repeat) patchChat(chat.jid, { archived: !chat.archived });
        return;
      }
      if (e.altKey && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
        const list = folderOpen ? lockedList.map((c) => c.jid) : visible.current;
        if (!list.length) return;
        e.preventDefault();
        const i = selected ? list.indexOf(selected) : -1;
        const next = e.key === "ArrowDown" ? Math.min(list.length - 1, i + 1) : Math.max(0, i === -1 ? 0 : i - 1);
        openChat(list[next]);
        return;
      }
      if (typing || e.altKey || e.repeat) return;
      if (e.key === "?") {
        e.preventDefault();
        setShortcutsOpen(true);
      } else if ((e.ctrlKey || e.metaKey) && e.key === "Enter" && selected && !videoCovers) {
        e.preventDefault();
        api
          .update(selected, { status: "resolvida" })
          .then((c) => {
            upsert(c);
            push("success", `${c.name} marcada como resolvida.`);
          })
          .catch((err) => push("error", `Não foi possível resolver. ${(err as Error).message}`));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selected, chats, openChat, upsert, push, patchChat, videoCovers, closeFolder, folderOpen, lockedList]);

  // Link "abrir conversa" (whatsapp://send?phone=...&text=...): abre a conversa do número com o
  // texto como rascunho. Nunca envia: quem confere e manda é a pessoa.
  useEffect(() => {
    const bridge = desktop();
    if (!bridge) return;
    const take = () =>
      void bridge.takeLink().then((link) => {
        if (!link) return;
        setSkipConnect(true);
        api
          // O link sempre traz o DDI: com "+", o servidor não acrescenta o 55 a números de 10 ou 11 dígitos.
          .openChat({ phone: `+${link.phone}` })
          .then((chat) => {
            if (link.text) drafts.set(chat.jid, link.text);
            upsert(chat);
            openChat(chat.jid);
          })
          .catch((e: Error) => push("error", `Não foi possível abrir a conversa do link. ${e.message}`));
      });
    take();
    return bridge.onLink(take);
  }, [upsert, openChat, push]);

  // Clique na notificação abre a conversa; "Configurações" na bandeja abre o painel.
  useEffect(() => {
    const bridge = desktop();
    if (!bridge) return;
    const offChat = bridge.onOpenChat((jid) => {
      setSkipConnect(true);
      openChat(jid);
    });
    const offSettings = bridge.onOpenSettings((tab) => {
      if (tab === "conta") setSettingsTab("conta");
      setSettingsOpen(true);
    });
    return () => {
      offChat();
      offSettings();
    };
  }, []);

  // Total de não lidas no ícone da barra de tarefas e na bandeja (só no app desktop).
  // Arquivadas não entram no selo da barra de tarefas, como no WhatsApp.
  const unreadTotal = useMemo(() => [...chats.values()].reduce((sum, c) => sum + (c.unread > 0 && !c.archived && !c.locked ? c.unread : 0), 0), [chats]);
  useEffect(() => {
    const bridge = desktop();
    if (!bridge) return;
    let alive = true;
    let media: MediaQueryList | null = null;
    const send = () => {
      if (!alive) return;
      bridge.setUnread(unreadTotal, unreadTotal > 0 ? badgeImage(unreadTotal) : null);
      // Redesenha no tamanho certo se a janela mudar para uma tela com outra escala.
      media?.removeEventListener("change", send);
      media = matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
      media.addEventListener("change", send);
    };
    send();
    // A Manrope só carrega quando usada; sem ela o canvas cairia na fonte padrão.
    if (unreadTotal > 0) void document.fonts.load(BADGE_FONT).then(send, () => {});
    return () => {
      alive = false;
      media?.removeEventListener("change", send);
    };
  }, [unreadTotal]);

  return (
    <CallAccessProvider value={callAccess}>
    <div className={`app${calls.supported && calls.call && !inVideoPanel ? " app--call" : ""}${video.layout}`} data-view={current ? "chat" : "list"} onDragOver={onAppDragOver} onDrop={onAppDrop}>
      {!inVideoPanel && <CallBar ctl={calls} onOpenChat={openChat} video={videoCalls} onShowVideo={video.show} />}
      {showConnect ? (
        <ConnectScreen connection={connection} pairing={pairing} onSkip={() => setSkipConnect(true)} />
      ) : (
        <>
          <ChatList
            useStatus={useStatus}
            useLabels={useLabels}
            usePriority={usePriority}
            chats={sorted}
            byJid={shown}
            labels={labels}
            selected={selected}
            onOpen={openChat}
            onOpenAt={openAt}
            focusId={focus?.id ?? null}
            onVisible={onVisible}
            connection={connection}
            online={online}
            onSettings={() => setSettingsOpen(true)}
            loaded={loaded}
            onPatch={patchChat}
            onNewChat={() => setContactsOpen(true)}
            onOpenPhone={openPhone}
            onStarred={() => setDialog("starred")}
            onCalls={hasCallHistory ? () => setCallsOpen(true) : undefined}
            onRefresh={refresh}
            onLock={
              locked
                ? (chat) => {
                    if (chat.locked || locked.defined) return lockChat(chat.jid, !chat.locked);
                    // O código é um só: outra conta pode tê-lo definido depois da última leitura.
                    api.locked().then(
                      (s) => {
                        setLocked(s);
                        if (s.defined) lockChat(chat.jid, true);
                        else setCodeFor({ define: true, lock: chat });
                      },
                      (e: Error) => push("error", e.message),
                    );
                  }
                : undefined
            }
            onLockedOpen={
              locked?.inUse
                ? // Relê a espera entre tentativas, que anda no servidor.
                  () =>
                    void api.locked().then(
                      (s) => {
                        setLocked(s);
                        setCodeFor({ define: !s.defined });
                      },
                      (e: Error) => push("error", e.message),
                    )
                : undefined
            }
            lockedChats={folderOpen ? lockedList : null}
            onLockedClose={closeFolder}
            panel={
              contactsOpen ? (
                <ContactsPanel
                  paused={!!contactTarget || dialog !== null}
                  onClose={() => setContactsOpen(false)}
                  onOpen={(target) => {
                    setContactsOpen(false);
                    openTarget(target);
                  }}
                  onNewContact={setContactTarget}
                  onNewGroup={() => setDialog("new-group")}
                />
              ) : callsOpen ? (
                <CallHistoryPanel
                  onClose={() => setCallsOpen(false)}
                  onOpenAt={(jid, id) => {
                    // A conversa pode não estar na lista carregada (antiga): pede ao servidor antes de abrir.
                    if (chats.has(jid)) return openAt(jid, id);
                    api
                      .openChat({ jid })
                      .then((chat) => {
                        upsert(chat);
                        openAt(jid, id);
                      })
                      .catch((e: Error) => push("error", `Não foi possível abrir a conversa. ${e.message}`));
                  }}
                />
              ) : null
            }
          />
          {current ? (
            <ChatView
              key={current.jid}
              chat={current}
              covered={videoCovers}
              focus={focus}
              labels={labels}
              connected={online && connection.status === "conectado"}
              jevReady={!!state?.classifier.configured}
              classifierName={state?.classifier.provider === "deepseek" ? "DeepSeek" : "Jev"}
              onBack={() => openChat(null)}
              notify={push}
              onChat={upsert}
              onOpen={(c) => {
                upsert(c);
                openChat(c.jid);
              }}
              quickReplies={quickReplies}
              sendTyping={!!state?.prefs.sendTyping}
              privateReply={privateReply}
              onPrivateReply={startPrivateReply}
              onContact={setContactTarget}
              incoming={incoming}
              onIncoming={clearIncoming}
              onSetupAi={() => {
                setSettingsTab("ia");
                setSettingsOpen(true);
              }}
            />
          ) : (
            <section className="chat-pane chat-pane--empty" aria-label="Nenhuma conversa aberta">
              <div className="empty">
                {fileDrag ? <Paperclip size={36} aria-hidden /> : <MessageSquareText size={36} aria-hidden />}
                <p className="empty__title">{fileDrag ? "Para qual conversa vai o arquivo?" : "Escolha uma conversa"}</p>
                <p className="hint">
                  {fileDrag
                    ? "Pare o arquivo sobre uma conversa da lista para abri-la, ou solte em cima dela para anexar."
                    : "Abra uma conversa da lista para ler, responder e classificar."}
                </p>
              </div>
            </section>
          )}
          {video.shownId && <VideoPanel key={video.shownId} ctl={calls} panel={video} onOpenChat={openChat} />}
        </>
      )}
      {state && settingsUsed.current && (
        <Suspense fallback={null}>
        <SettingsDrawer
          open={settingsOpen}
          initialTab={settingsTab}
          state={state}
          onClose={() => {
            setSettingsOpen(false);
            setSettingsTab(undefined);
          }}
          onSaved={(s, text) => {
            setState(s);
            loadQuickReplies();
            push("success", text);
          }}
          notify={push}
        />
        </Suspense>
      )}
      {shortcutsOpen && <ShortcutsDialog onClose={() => setShortcutsOpen(false)} />}
      <Exit value={dialog}>
        {(kind) =>
          kind === "new-group" ? (
            <NewGroupDialog
              onClose={() => setDialog(null)}
              onOpen={(chat) => {
                setContactsOpen(false);
                openTarget(chat);
              }}
            />
          ) : (
            <StarredDialog chats={chats} onClose={() => setDialog(null)} onOpenAt={openAt} />
          )
        }
      </Exit>
      <Exit value={codeFor}>
        {(ask) => <LockedCodeDialog define={ask.define} retryAfterMs={(!ask.define && locked?.retryAfterMs) || 0} onDone={onCodeDone} onClose={() => setCodeFor(null)} />}
      </Exit>
      <Exit value={contactTarget}>{(target) => <ContactForm target={target} connected={online && connection.status === "conectado"} notify={push} onClose={() => setContactTarget(null)} />}</Exit>
      <UpdateDialog
        onShowVersions={() => {
          setSettingsTab("geral");
          setSettingsOpen(true);
        }}
      />
      <Toasts toasts={toasts} dismiss={dismiss} />
      <div className="build-badge" aria-hidden="true">
        {formatBuild(__APP_VERSION__, __BUILD_DATE__)}
      </div>
    </div>
    </CallAccessProvider>
  );
}

// `?janela=video` é a janela flutuante do app desktop: só o vídeo, sem montar o app nem tocar nas conversas.
const floating = new URLSearchParams(location.search).get("janela") === "video";

createRoot(document.getElementById("root")!).render(
  floating ? (
    <FloatingVideo />
  ) : (
    <LockGate>
      <App />
    </LockGate>
  ),
);
