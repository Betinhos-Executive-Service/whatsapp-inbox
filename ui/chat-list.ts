import type { Chat } from "./api.ts";

/**
 * Duas conversas são iguais quando todo campo é igual. Campos simples comparam direto; os aninhados
 * (`ai`, `aiUsage`, `pins`, `extraLabels`, `pendingDraft`) comparam por JSON, porque o servidor
 * sempre os monta na mesma ordem de chaves e a lista tem poucos desses campos preenchidos.
 */
export function sameChat(a: Chat, b: Chat): boolean {
  const ka = Object.keys(a) as (keyof Chat)[];
  if (ka.length !== Object.keys(b).length) return false;
  for (const k of ka) {
    const x = a[k];
    const y = b[k];
    if (x === y) continue;
    if (typeof x !== "object" || typeof y !== "object" || x === null || y === null) return false;
    if (JSON.stringify(x) !== JSON.stringify(y)) return false;
  }
  return true;
}

/**
 * Junta a lista recém-lida do servidor com a que a tela já tem: conversa igual mantém o objeto
 * anterior (o `memo` de `ChatItem` não redesenha), a que mudou entra nova e a que sumiu sai.
 * A ordem é a da lista nova. Sem nenhuma mudança devolve o próprio `prev` (nada a redesenhar).
 */
export function mergeChats(prev: Map<string, Chat>, list: Chat[]): Map<string, Chat> {
  const next = new Map<string, Chat>();
  let changed = prev.size !== list.length;
  let i = 0;
  const prevKeys = changed ? null : [...prev.keys()];
  for (const c of list) {
    const old = prev.get(c.jid);
    const keep = old && sameChat(old, c) ? old : c;
    if (keep !== old || (prevKeys && prevKeys[i] !== c.jid)) changed = true;
    next.set(c.jid, keep);
    i++;
  }
  return changed || next.size !== prev.size ? next : prev;
}
