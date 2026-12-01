import type { Connection } from "./api.ts";

export const SYNC_DONE_MS = 3000;

export type SyncInput = Pick<Connection, "status" | "syncing" | "received">;
export type SyncBadge = { tone: "neutral" | "warning" | "success"; icon: "spin" | "check"; label: string; title: string };

const n = (v: number) => v.toLocaleString("pt-BR");

/**
 * Selo da fila offline (conectado): `done` é a contagem de "acabou de terminar" (ou null).
 * Devolve null quando o selo comum de conexão vale (Conectado, Reconectando etc.).
 */
export function syncBadge(c: SyncInput, done: number | null): SyncBadge | null {
  if (c.status !== "conectado") return null;
  if (c.syncing) {
    const r = c.received ?? 0;
    if (r <= 0) return { tone: "neutral", icon: "spin", label: "Atualizando", title: "Recebendo as mensagens que chegaram enquanto o app esteve fechado" };
    return { tone: "warning", icon: "spin", label: `Recebendo ${n(r)} ${r === 1 ? "mensagem" : "mensagens"}`, title: "Recebendo as mensagens que chegaram enquanto o app esteve fechado" };
  }
  if (done && done > 0) return { tone: "success", icon: "check", label: `Tudo em dia · ${n(done)} ${done === 1 ? "recebida" : "recebidas"}`, title: "Todas as mensagens que chegaram com o app fechado já estão aqui" };
  return null;
}

/**
 * Acompanha a fila: quando termina com mensagens recebidas, avisa a contagem por `SYNC_DONE_MS`
 * e depois volta a null. Fila sem mensagem, nova fila ou queda de conexão cancelam o aviso.
 */
export function createSyncDone(onChange: (done: number | null) => void, ms = SYNC_DONE_MS) {
  let wasSyncing = false;
  let last = 0;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let showing = false;
  const clear = () => {
    if (timer) clearTimeout(timer);
    timer = null;
    if (showing) onChange(null);
    showing = false;
  };
  return {
    update(c: SyncInput) {
      const syncing = c.status === "conectado" && !!c.syncing;
      if (syncing) {
        clear();
        last = c.received ?? 0;
      } else if (wasSyncing && c.status === "conectado" && (c.received ?? last) > 0) {
        // O N vale o do estado final: a fila curta pode terminar (aviso) antes do 1º tique mandar a contagem.
        showing = true;
        onChange(c.received ?? last);
        timer = setTimeout(() => {
          timer = null;
          showing = false;
          onChange(null);
        }, ms);
      } else if (c.status !== "conectado") {
        clear();
      }
      wasSyncing = syncing;
    },
    dispose() {
      if (timer) clearTimeout(timer);
      timer = null;
      showing = false;
    },
  };
}

/**
 * Fim da fila offline (sincronizando → conectado sem fila): chama `onEnd` uma vez por fila, para a tela
 * reler a lista. Um `reload` no meio da fila pode ter trazido um retrato velho, e o que mudou entre o 1º
 * `reload` e a abertura do `EventSource` não chega por evento. Queda no meio da fila não é fim.
 */
export function createSyncEnd(onEnd: () => void) {
  let wasSyncing = false;
  return (c: SyncInput) => {
    const syncing = c.status === "conectado" && !!c.syncing;
    if (wasSyncing && !syncing && c.status === "conectado") onEnd();
    wasSyncing = syncing;
  };
}
