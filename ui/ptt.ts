// Apertar para falar (sem React): quando o microfone abre, que teclas valem e a fila de pedidos de mudo.
import type { Call } from "./call-state.ts";

export type PttState = {
  /** `null` = desligado, sem chamada ou chamada ainda tocando/encerrada: nada muda no microfone. */
  callId: string | null;
  /** Chamada conectada: só aqui a tecla abre o microfone. */
  active: boolean;
  pressed: boolean;
  /** Botão "Mudo": trava o microfone fechado mesmo com a tecla pressionada. */
  manual: boolean;
  /** O pedido de fechar falhou: o microfone segue aberto até um pedido dar certo, e a faixa diz isso. */
  stuckOpen: boolean;
};

export type PttEvent =
  | { type: "sync"; call: (Pick<Call, "id" | "state"> & { muted?: boolean }) | null; enabled: boolean }
  | { type: "press" }
  | { type: "release" }
  | { type: "toggleMute" }
  | { type: "sent"; muted: boolean; ok: boolean };

export const PTT_OFF: PttState = { callId: null, active: false, pressed: false, manual: false, stuckOpen: false };

/** O microfone só fica aberto com a tecla pressionada e sem o mudo manual. */
export const pttMuted = (s: PttState): boolean => s.manual || !s.pressed;

export function pttReducer(s: PttState, e: PttEvent): PttState {
  if (e.type === "sync") {
    const c = e.call;
    if (!e.enabled || !c || c.state === "ringing" || c.state === "ended") return PTT_OFF;
    const active = c.state === "active";
    // Ligar a preferência com o mudo já ligado não pode deixar a tecla abrir o microfone.
    if (s.callId !== c.id) return { ...PTT_OFF, callId: c.id, active, manual: !!c.muted };
    return s.active === active ? s : { ...s, active, pressed: active && s.pressed };
  }
  if (s.callId === null) return s;
  if (e.type === "toggleMute") return { ...s, manual: !s.manual };
  if (e.type === "sent") {
    const stuckOpen = e.muted && !e.ok;
    return stuckOpen === s.stuckOpen ? s : { ...s, stuckOpen };
  }
  const pressed = e.type === "press" && s.active;
  return pressed === s.pressed ? s : { ...s, pressed };
}

type KeyInfo = { code: string; repeat: boolean; ctrlKey: boolean; altKey: boolean; metaKey: boolean };

/** Teclas que não digitam nem editam: valem mesmo com o cursor num campo de texto. */
export const worksWhileTyping = (code: string): boolean => /^(F\d+|(Control|Alt|Shift|Meta)(Left|Right)|CapsLock|ScrollLock|Pause)$/.test(code);

/**
 * O que fazer com um `keydown`: `press` abre o microfone, `swallow` só impede o efeito da tecla
 * (repetição), `null` deixa a tecla seguir (outra tecla, atalho ou tecla que digita com o foco num campo de texto).
 */
export function pttKeyDown(e: KeyInfo, key: string, inTextField: boolean): "press" | "swallow" | null {
  if (e.code !== key || (inTextField && !worksWhileTyping(key))) return null;
  // Ctrl+K e companhia continuam atalhos; a própria tecla modificadora, quando escolhida, vale.
  if ((e.ctrlKey || e.altKey || e.metaKey) && !/^(Control|Alt|Meta|Shift)/.test(key)) return null;
  return e.repeat ? "swallow" : "press";
}

const NOT_TEXT = new Set(["button", "checkbox", "radio", "range", "submit", "reset", "color", "file"]);

/** Campo em que se digita. Botão, caixa de marcar e lista não contam. */
export function isTextField(el: { tagName?: string; type?: string; isContentEditable?: boolean } | null): boolean {
  if (!el) return false;
  if (el.isContentEditable || el.tagName === "TEXTAREA") return true;
  return el.tagName === "INPUT" && !NOT_TEXT.has(el.type ?? "text");
}

const KEY_NAMES: Record<string, string> = {
  Space: "Espaço", Enter: "Enter", Backquote: "`", CapsLock: "Caps Lock", Backspace: "Backspace",
  ControlLeft: "Ctrl esquerdo", ControlRight: "Ctrl direito", ShiftLeft: "Shift esquerdo", ShiftRight: "Shift direito",
  AltLeft: "Alt esquerdo", AltRight: "Alt direito", MetaLeft: "Windows esquerdo", MetaRight: "Windows direito",
};

/** Nome da tecla (`KeyboardEvent.code`) na tela. */
export function keyLabel(code: string): string {
  return KEY_NAMES[code] ?? code.replace(/^(Key|Digit)/, "").replace(/^Numpad/, "Num ");
}

/** Teclas que ficam para a tela e não podem virar a de falar. */
export const canBeTalkKey = (code: string): boolean => code !== "" && code !== "Escape" && code !== "Tab";

/**
 * Manda os pedidos de mudo um de cada vez, na ordem, e só o mais novo: apertar e soltar depressa não
 * deixa o pedido de abrir chegar depois do de fechar. Fechar o microfone é tentado de novo se falhar.
 */
export function createMuteQueue(send: (id: string, muted: boolean) => Promise<unknown>, onError: (muted: boolean, error: unknown) => void) {
  let next: { id: string; muted: boolean } | null = null;
  let running = false;
  const run = async () => {
    running = true;
    let failures = 0;
    while (next) {
      const job: { id: string; muted: boolean } = next;
      next = null;
      try {
        await send(job.id, job.muted);
        failures = 0;
      } catch (e) {
        // Pedido mais novo na fila: ele ganha as próprias tentativas.
        if (next) {
          failures = 0;
          continue;
        }
        if (job.muted && ++failures < 3) next = job;
        else onError(job.muted, e);
      }
    }
    running = false;
  };
  return (id: string, muted: boolean) => {
    next = { id, muted };
    if (!running) void run();
  };
}
