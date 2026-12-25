// Lógica pura do histórico de ligações (sem React). Contrato: docs/features/chamadas-voz-video/contrato.md.
import { formatElapsed } from "./call-state.ts";

export type CallHistoryItem = {
  chatJid: string;
  /** Id da mensagem da ligação na conversa. */
  id: string;
  at: number;
  name: string;
  isGroup: boolean;
  direction: "in" | "out";
  /** Recebida e não atendida. */
  missed: boolean;
  /** `connected`, `missed`, `rejected`…; `null` em registro antigo. */
  outcome: string | null;
  video: boolean;
  seconds: number | null;
};

export type CallHistoryPage = { items: CallHistoryItem[]; next: string | null };

/** Segunda linha: "Feita · 01:05", "Perdida", "Recusada · vídeo". Sem duração, só o tipo. */
export function callSummary(c: CallHistoryItem): string {
  const kind = c.missed ? "Perdida" : c.direction === "out" ? "Feita" : c.outcome === "rejected" ? "Recusada" : "Recebida";
  return [kind, c.video && "vídeo", c.isGroup && "em grupo", c.seconds && formatElapsed(0, c.seconds * 1000)].filter(Boolean).join(" · ");
}

/** Junta a primeira página relida (chegou ligação nova) com o que já estava na tela, sem repetir. */
export function mergeCalls(shown: CallHistoryItem[], fresh: CallHistoryItem[]): CallHistoryItem[] {
  const key = (c: CallHistoryItem) => `${c.chatJid}/${c.id}`;
  const seen = new Set(fresh.map(key));
  return [...fresh, ...shown.filter((c) => !seen.has(key(c)))].sort((a, b) => b.at - a.at);
}
