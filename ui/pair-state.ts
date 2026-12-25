// Lógica pura do "conectar com número de telefone" (sem React): passos da tela e textos.

export type PairState = {
  step: "qr" | "phone" | "code";
  busy: boolean;
  /** `null` enquanto pede, ou quando o código deixou de valer. */
  code: string | null;
  /** Epoch em ms em que o código vence. */
  expiresAt: number;
  error: string | null;
};

export type PairAction =
  | { type: "open" }
  | { type: "back" }
  | { type: "request" }
  | { type: "code"; code: string; expiresAt: number }
  | { type: "fail"; error: string }
  /** O código, na tela ou a caminho, deixou de valer (venceu, conexão caiu ou o WhatsApp avisou). */
  | { type: "lost"; error: string };

export const PAIR_START: PairState = { step: "qr", busy: false, code: null, expiresAt: 0, error: null };

export function pairReducer(state: PairState, action: PairAction): PairState {
  switch (action.type) {
    case "open":
      return { ...PAIR_START, step: "phone" };
    case "back":
      return PAIR_START;
    case "request":
      return { ...state, busy: true, code: null, error: null };
    case "code":
      return { step: "code", busy: false, code: action.code, expiresAt: action.expiresAt, error: null };
    case "fail":
      return { ...state, busy: false, error: action.error };
    case "lost":
      return state.code || state.busy ? { ...state, busy: false, code: null, error: action.error } : state;
  }
}

/** `ABCD1234` → `ABCD-1234`, como o celular mostra. */
export function formatPairCode(code: string): string {
  return `${code.slice(0, 4)}-${code.slice(4)}`;
}
