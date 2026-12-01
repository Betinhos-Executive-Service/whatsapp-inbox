export type WaVersion = [number, number, number];
type Source = (options: RequestInit) => Promise<{ version: number[]; isLatest: boolean }>;

/** Lê a versão guardada nas configurações; valor inválido conta como ausente. */
export function parseVersion(raw: string | null | undefined): WaVersion | undefined {
  try {
    const v: unknown = JSON.parse(raw ?? "");
    return Array.isArray(v) && v.length === 3 && v.every((n) => Number.isInteger(n) && n >= 0) ? (v as WaVersion) : undefined;
  } catch {
    return undefined;
  }
}

/** A mais nova das versões conhecidas: a versão anunciada nunca volta para trás. */
export function newest(...versions: (WaVersion | undefined)[]): WaVersion | undefined {
  let best: WaVersion | undefined;
  for (const v of versions) {
    if (!v) continue;
    const diff = best ? v.map((n, i) => n - best![i]).find((d) => d !== 0) ?? 0 : 1;
    if (diff > 0) best = v;
  }
  return best;
}

/**
 * Consulta as fontes em paralelo e devolve a versão mais nova confirmada por alguma delas.
 * Fonte que falhou, demorou mais que `timeoutMs` ou devolveu só a versão embutida (isLatest=false) não conta.
 */
export async function latestVersion(sources: Source[], timeoutMs = 6000): Promise<WaVersion | undefined> {
  // O prazo vale mesmo para a fonte que ignora o `signal` (a consulta do Baileys ao GitHub ignora):
  // sem ele, uma resposta presa segurava a abertura da conexão em "Iniciando" por minutos.
  const late = () => new Promise<never>((_, reject) => setTimeout(() => reject(new Error("timeout")), timeoutMs).unref());
  const results = await Promise.allSettled(sources.map((s) => Promise.race([s({ signal: AbortSignal.timeout(timeoutMs) }), late()])));
  return newest(...results.map((r) => (r.status === "fulfilled" && r.value.isLatest ? parseVersion(JSON.stringify(r.value.version)) : undefined)));
}
