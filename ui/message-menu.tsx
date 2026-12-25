import { exitAttrs, useClosing, useMenuReturnFocus } from "./exit.tsx";
import { growFrom, type Point } from "./motion.ts";
import { Brush, Languages, CheckSquare, ChevronLeft, Copy, Download, Eye, Forward, ImageIcon, Info, MessageCircleReply, Pencil, Pin, PinOff, Plus, Reply, Star, StarOff, Sticker, Trash2, UserRound } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { mediaUrl, type Message } from "./api.ts";
import { EmojiPicker, rememberEmoji } from "./emoji.tsx";
import { canEdit, REACTIONS } from "./message-extras.tsx";
import { canCopyFiles, canCopyMedia } from "./media.tsx";

/** Mensagem e ponto da tela onde o menu abre (clique direito ou botão "Mais opções"). `from`, quando o
 * gatilho não é esse ponto (botão, teclado), é de onde o menu cresce. */
export type MenuAt = { message: Message; x: number; y: number; from?: Point };

export type MessageMenuActions = {
  onReply: (m: Message) => void;
  onReact: (m: Message, emoji: string) => void;
  onCopy: (m: Message) => void;
  /** Imagem como imagem; outros arquivos como arquivo (colar no Explorer, e-mail etc.). */
  onCopyMedia: (m: Message) => void;
  /** Copia como arquivos (um ou o álbum inteiro), para colar em pasta, e-mail etc. */
  onCopyFiles: (messages: Message[]) => void;
  /** Abre a visualização dentro do app, sem baixar. */
  onView: (m: Message) => void;
  /** Abre a imagem no editor; o resultado entra na bandeja de anexos desta conversa. */
  onEditImage: (m: Message) => void;
  onForward: (m: Message) => void;
  onEdit: (m: Message) => void;
  onDelete: (m: Message) => void;
  onAuthor: (jid: string, name: string) => void;
  onStar: (m: Message) => void;
  /** Fixar por `seconds` ou desafixar (null). */
  onPin: (m: Message, seconds: number | null) => void;
  /** Responder em particular a quem escreveu no grupo. */
  onPrivateReply: (m: Message) => void;
  /** Entra no modo de seleção com esta mensagem marcada. */
  onSelect: (m: Message) => void;
  /** Info da mensagem: quando foi entregue, lida e ouvida (por quem, em grupo). */
  onInfo: (m: Message) => void;
  /** Imagem vira figurinha na bandeja de anexos desta conversa. */
  onSticker: (m: Message) => void;
  /** Pede a tradução para o idioma padrão (recebidas de texto). */
  onTranslate: (m: Message) => void;
};

/** Prazos que o WhatsApp oferece para fixar. */
const PIN_TIMES = [
  { label: "24 horas", seconds: 86400 },
  { label: "7 dias", seconds: 604800 },
  { label: "30 dias", seconds: 2592000 },
];

/** `keep`: não fecha o menu (troca de submenu); `sub`: abre submenu. */
type Item = { id: string; label: string; icon: ReactNode; danger?: boolean; disabled?: boolean; href?: string; keep?: boolean; sub?: boolean; run?: () => void };

/** Menu de contexto da mensagem, com as ações do WhatsApp. Fecha com Esc, clique fora ou rolagem. */
export function MessageMenu({ at, canAct, hasText, canTranslate, album, author, pinned, canPrivateReply, actions, onClose }: {
  /** Mensagem já fixada na conversa. */
  pinned: boolean;
  canPrivateReply: boolean;
  at: MenuAt;
  /** WhatsApp conectado: responder, reagir, encaminhar e editar dependem dele. */
  canAct: boolean;
  /** Tem texto ou legenda para copiar. */
  hasText: boolean;
  /** Recebida de texto que dá para traduzir agora (servidor com tradução, ainda sem tradução à vista). */
  canTranslate: boolean;
  /** Álbum a que a mídia pertence, para copiar tudo de uma vez. */
  album: Message[] | null;
  /** Autor em grupo (mensagem de outra pessoa). */
  author: { jid: string; name: string } | null;
  actions: MessageMenuActions;
  onClose: () => void;
}) {
  const m = at.message;
  const mine = m.reactions.find((r) => r.fromMe)?.emoji ?? null;
  const image = m.media?.type === "image" || m.media?.type === "sticker";
  const viewable = image || m.media?.type === "document";
  const panel = useRef<HTMLDivElement>(null);
  const closing = useClosing();
  const [pos, setPos] = useState({ left: at.x, top: at.y });
  const [view, setView] = useState<"main" | "pin">("main");
  /** Painel completo de emojis no lugar das 6 reações. */
  const [more, setMore] = useState(false);
  const call = m.kind === "call";
  /** Depois de trocar de painel (submenu, emojis), o conteúdo novo entra junto, sem cascata. */
  const swapped = useRef(false);
  if (view !== "main" || more) swapped.current = true;
  useMenuReturnFocus(panel, closing);

  const items: Item[] = m.deleted
    ? [{ id: "delete", label: "Apagar", icon: <Trash2 size={16} aria-hidden />, danger: true, run: () => actions.onDelete(m) }]
    : view === "pin"
      ? [
          { id: "back", label: "Fixar por quanto tempo?", icon: <ChevronLeft size={16} aria-hidden />, keep: true, run: () => setView("main") },
          ...PIN_TIMES.map((t) => ({ id: `pin-${t.seconds}`, label: t.label, icon: <Pin size={16} aria-hidden />, disabled: !canAct, run: () => actions.onPin(m, t.seconds) })),
        ]
    : [
        ...(call ? [] : [{ id: "reply", label: "Responder", icon: <Reply size={16} aria-hidden />, disabled: !canAct, run: () => actions.onReply(m) }]),
        ...(canPrivateReply ? [{ id: "private", label: "Responder em particular", icon: <MessageCircleReply size={16} aria-hidden />, disabled: !canAct, run: () => actions.onPrivateReply(m) }] : []),
        ...(hasText ? [{ id: "copy", label: "Copiar", icon: <Copy size={16} aria-hidden />, run: () => actions.onCopy(m) }] : []),
        ...(canTranslate ? [{ id: "translate", label: "Traduzir", icon: <Languages size={16} aria-hidden />, run: () => actions.onTranslate(m) }] : []),
        ...(m.media && canCopyMedia(m)
          ? [{ id: "copy-media", label: image ? "Copiar imagem" : "Copiar arquivo", icon: image ? <ImageIcon size={16} aria-hidden /> : <Copy size={16} aria-hidden />, run: () => actions.onCopyMedia(m) }]
          : []),
        ...(image && canCopyFiles() ? [{ id: "copy-file", label: "Copiar como arquivo", icon: <Copy size={16} aria-hidden />, run: () => actions.onCopyFiles([m]) }] : []),
        ...(album && canCopyFiles() ? [{ id: "copy-album", label: `Copiar álbum (${album.length} arquivos)`, icon: <Copy size={16} aria-hidden />, run: () => actions.onCopyFiles(album) }] : []),
        ...(viewable ? [{ id: "view", label: "Visualizar", icon: <Eye size={16} aria-hidden />, run: () => actions.onView(m) }] : []),
        ...(m.media?.type === "image" ? [{ id: "edit-image", label: "Editar e enviar", icon: <Brush size={16} aria-hidden />, disabled: !canAct, run: () => actions.onEditImage(m) }] : []),
        ...(m.media?.type === "image" ? [{ id: "to-sticker", label: "Enviar como figurinha", icon: <Sticker size={16} aria-hidden />, disabled: !canAct, run: () => actions.onSticker(m) }] : []),
        ...(call ? [] : [{ id: "forward", label: "Encaminhar", icon: <Forward size={16} aria-hidden />, disabled: !canAct, run: () => actions.onForward(m) }]),
        { id: "star", label: m.starred ? "Desfavoritar" : "Favoritar", icon: m.starred ? <StarOff size={16} aria-hidden /> : <Star size={16} aria-hidden />, run: () => actions.onStar(m) },
        ...(call
          ? []
          : pinned
            ? [{ id: "unpin", label: "Desafixar", icon: <PinOff size={16} aria-hidden />, disabled: !canAct, run: () => actions.onPin(m, null) }]
            : [{ id: "pin", label: "Fixar", icon: <Pin size={16} aria-hidden />, disabled: !canAct, keep: true, sub: true, run: () => setView("pin") }]),
        ...(m.media ? [{ id: "download", label: "Baixar arquivo", icon: <Download size={16} aria-hidden />, href: mediaUrl(m, true) }] : []),
        ...(canEdit(m) ? [{ id: "edit", label: "Editar", icon: <Pencil size={16} aria-hidden />, disabled: !canAct, run: () => actions.onEdit(m) }] : []),
        ...(m.fromMe && !m.pending ? [{ id: "info", label: "Info", icon: <Info size={16} aria-hidden />, run: () => actions.onInfo(m) }] : []),
        { id: "select", label: "Selecionar mensagens", icon: <CheckSquare size={16} aria-hidden />, run: () => actions.onSelect(m) },
        ...(author ? [{ id: "author", label: `Ver perfil de ${author.name}`, icon: <UserRound size={16} aria-hidden />, run: () => actions.onAuthor(author.jid, author.name) }] : []),
        { id: "delete", label: "Apagar", icon: <Trash2 size={16} aria-hidden />, danger: true, run: () => actions.onDelete(m) },
      ];

  // Cabe na tela: abre para cima/esquerda quando falta espaço.
  useLayoutEffect(() => {
    const el = panel.current;
    if (!el) return;
    // `offset*`: a entrada encolhe o painel, e `getBoundingClientRect` mediria encolhido.
    const { offsetWidth: width, offsetHeight: height } = el;
    const gap = 8;
    setPos({
      left: Math.max(gap, Math.min(at.x, window.innerWidth - width - gap)),
      top: Math.max(gap, at.y + height + gap > window.innerHeight ? at.y - height : at.y),
    });
    if (!more) el.querySelector<HTMLElement>("[role=menuitem]:not(:disabled)")?.focus();
  }, [at, view, more]);

  useLayoutEffect(() => growFrom(panel.current, at.from ?? at));

  useEffect(() => {
    const onDown = (e: PointerEvent) => !panel.current?.contains(e.target as Node) && onClose();
    const onScroll = (e: Event) => !panel.current?.contains(e.target as Node) && onClose();
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onClose);
    window.addEventListener("blur", onClose);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", onClose);
      window.removeEventListener("blur", onClose);
    };
  }, [onClose]);

  const onKeyDown = (e: React.KeyboardEvent) => {
    // Com o painel de emojis aberto, as teclas são dele (busca, Esc).
    if (more) {
      if (e.key === "Escape" && !e.defaultPrevented) onClose();
      return;
    }
    const list = [...(panel.current?.querySelectorAll<HTMLElement>("[role=menuitem]:not(:disabled)") ?? [])];
    const i = list.indexOf(document.activeElement as HTMLElement);
    const go = (n: number) => list[(n + list.length) % list.length]?.focus();
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      onClose();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      go(i + 1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      go(i - 1);
    } else if (e.key === "ArrowRight" && list[i]?.dataset.emoji) {
      e.preventDefault();
      go(i + 1);
    } else if (e.key === "ArrowLeft" && list[i]?.dataset.emoji) {
      e.preventDefault();
      go(i - 1);
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      go(e.key === "Home" ? 0 : list.length - 1);
    }
  };

  const pick = (run?: () => void) => {
    onClose();
    run?.();
  };

  return (
    <div ref={panel} className={`bt-menu__panel ctx-menu${more ? " ctx-menu--emoji" : ""}`} role="menu" aria-label="Opções da mensagem" style={pos} data-swapped={swapped.current || undefined} onKeyDown={onKeyDown} {...exitAttrs(closing)} onContextMenu={(e) => e.preventDefault()}>
      {more && (
        <EmojiPicker
          onPick={(emoji) => {
            rememberEmoji(emoji);
            pick(() => actions.onReact(m, mine === emoji ? "" : emoji));
          }}
          onClose={onClose}
        />
      )}
      {!more && !m.deleted && !call && view === "main" && (
        <div className="ctx-menu__reactions" role="group" aria-label="Reagir">
          {REACTIONS.map((emoji) => (
            <button
              key={emoji}
              type="button"
              role="menuitem"
              data-emoji
              className="ctx-menu__emoji"
              aria-label={mine === emoji ? `Tirar reação ${emoji}` : `Reagir com ${emoji}`}
              aria-pressed={mine === emoji || undefined}
              disabled={!canAct}
              onClick={() => pick(() => actions.onReact(m, mine === emoji ? "" : emoji))}
            >
              {emoji}
            </button>
          ))}
          <button type="button" role="menuitem" data-emoji className="ctx-menu__emoji" aria-label="Mais emojis" title="Mais emojis" disabled={!canAct} onClick={() => setMore(true)}>
            <Plus size={16} aria-hidden />
          </button>
        </div>
      )}
      {!more && items.map((item) =>
        item.href ? (
          <a key={item.id} role="menuitem" className="bt-menu__item" href={item.href} download onClick={() => setTimeout(onClose)}>
            <span className="bt-menu__icon">{item.icon}</span>
            <span>{item.label}</span>
          </a>
        ) : (
          <button
            key={item.id}
            type="button"
            role="menuitem"
            className={`bt-menu__item${item.danger ? " bt-menu__item--danger" : ""}${item.id === "back" ? " ctx-menu__back" : ""}`}
            disabled={item.disabled}
            aria-haspopup={item.sub ? "menu" : undefined}
            onClick={() => (item.keep ? item.run?.() : pick(item.run))}
          >
            <span className="bt-menu__icon">{item.icon}</span>
            <span>{item.label}</span>
          </button>
        ),
      )}
    </div>
  );
}
