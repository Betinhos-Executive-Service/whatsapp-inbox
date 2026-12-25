// Bloqueio do app: a parte sem React. Só o servidor Rust tem as rotas `/api/lock` (404 no Node/Electron).

export type LockStatus = { enabled: boolean; locked: boolean; autoLockMinutes: number; retryAfterMs?: number };

/** Evento enviado por main.tsx a cada `lock` do SSE. */
export const LOCK_EVENT = "inbox:lock";
export const MIN_PASSWORD = 6;
/** Palavra digitada para confirmar o "Esqueci a senha"; o servidor confere a mesma. */
export const FORGOT_WORD = "APAGAR";
export const AUTO_LOCK = [
  { value: "0", label: "Nunca" },
  { value: "1", label: "1 min" },
  { value: "5", label: "5 min" },
  { value: "15", label: "15 min" },
  { value: "60", label: "60 min" },
];

/** Conversa aberta quando o app bloqueou, ou a do aviso clicado durante o bloqueio: é onde ele volta. Só na memória. */
export const resume: { jid: string | null } = { jid: null };

export function isLockShortcut(e: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean; altKey: boolean; key: string }): boolean {
  return (e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === "l";
}

/** Por que a senha nova não serve; null = serve. Conta caracteres como o servidor, não unidades UTF-16. */
export function newPasswordError(password: string, repeat: string): { field: "password" | "repeat"; text: string } | null {
  if ([...password].length < MIN_PASSWORD) return { field: "password", text: `Use pelo menos ${MIN_PASSWORD} caracteres.` };
  if (password !== repeat) return { field: "repeat", text: "As senhas não são iguais." };
  return null;
}

/** "Tente de novo em 8 s"; null quando já pode. */
export function waitText(ms: number): string | null {
  return ms > 0 ? `Tente de novo em ${Math.ceil(ms / 1000)} s` : null;
}

/** Avisa que há alguém usando o app sem teclado nem mouse (gravando um áudio). O `LockGate` liga isto ao servidor. */
export const activity = { note: () => {} };
