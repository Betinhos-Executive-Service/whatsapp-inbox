import { z } from "zod";
import type { Store } from "./db.ts";

/** Preferências do app. Ficam no banco local (tabela settings, chave "prefs"). */
export const prefsSchema = z.object({
  notifyEnabled: z.boolean(),
  notifySound: z.boolean(),
  /** Mostrar o texto da mensagem na notificação (desligado = só "Nova mensagem"). */
  notifyPreview: z.boolean(),
  /** Horário de silêncio "HH:mm"; os dois vazios = desligado. Pode atravessar a meia-noite. */
  quietStart: z.string().regex(/^([01]\d|2[0-3]):[0-5]\d$/).nullable(),
  quietEnd: z.string().regex(/^([01]\d|2[0-3]):[0-5]\d$/).nullable(),
  startWithWindows: z.boolean(),
  startMinimized: z.boolean(),
  /** Mostrar "digitando..." ao contato enquanto você escreve. */
  sendTyping: z.boolean(),
  /** Aparência: segue o Windows, claro ou escuro. */
  theme: z.enum(["system", "light", "dark"]),
  /** Estilo da interface: muda visual e layout do app inteiro. */
  uiStyle: z.enum(["classic", "minimal", "glass"]),
  /** Cor de destaque (botões de ação, seleção, abas ativas). */
  accent: z.enum(["blue", "green", "purple", "orange", "graphite"]),
  /** Tamanho do texto (zoom da interface). */
  textSize: z.enum(["small", "normal", "large"]),
  /** Densidade da lista de conversas. */
  density: z.enum(["comfortable", "compact"]),
  /** Cantos arredondados ou retos. */
  corners: z.enum(["rounded", "square"]),
  /** Reduzir animações e transições. */
  reduceMotion: z.boolean(),
  /** Status Aberta/Aguardando/Resolvida: desligado esconde abas e botões de status. */
  useStatus: z.boolean(),
  /** Etiquetas: desligado esconde o filtro, o seletor e as etiquetas na lista. */
  useLabels: z.boolean(),
  /** Classificação por IA (etiqueta sugerida, urgência, prioridade): desligado não chama a IA nem mostra o palpite. */
  useAiClassify: z.boolean(),
  /** Prioridade: desligado esconde as cores de prioridade e a ordem "Responder primeiro". */
  usePriority: z.boolean(),
  /** Perfil do contato gerado por IA, no painel do contato. */
  usePersona: z.boolean(),
  /** Botão do Claude que lê a conversa e agenda o serviço. */
  useClaudeAgent: z.boolean(),
});

export type Prefs = z.infer<typeof prefsSchema>;

export const DEFAULT_PREFS: Prefs = {
  notifyEnabled: true,
  notifySound: true,
  notifyPreview: true,
  quietStart: null,
  quietEnd: null,
  startWithWindows: false,
  startMinimized: true,
  sendTyping: false,
  theme: "system",
  uiStyle: "classic",
  accent: "blue",
  textSize: "normal",
  density: "comfortable",
  corners: "rounded",
  reduceMotion: false,
  useStatus: true,
  useLabels: true,
  useAiClassify: true,
  usePriority: true,
  usePersona: true,
  useClaudeAgent: true,
};

export function readPrefs(store: Store): Prefs {
  try {
    const saved = JSON.parse(store.getSetting("prefs") ?? "{}");
    const parsed = prefsSchema.partial().safeParse(saved);
    return { ...DEFAULT_PREFS, ...(parsed.success ? parsed.data : {}) };
  } catch {
    return DEFAULT_PREFS;
  }
}

export function savePrefs(store: Store, patch: Partial<Prefs>): Prefs {
  const next = { ...readPrefs(store), ...patch };
  store.setSetting("prefs", JSON.stringify(next));
  return next;
}

const clock = new Intl.DateTimeFormat("en-GB", { timeZone: "America/Sao_Paulo", hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

/** Dentro do horário de silêncio, no fuso de São Paulo. */
export function inQuietHours(prefs: Prefs, now = new Date()): boolean {
  if (!prefs.quietStart || !prefs.quietEnd || prefs.quietStart === prefs.quietEnd) return false;
  const t = clock.format(now);
  return prefs.quietStart < prefs.quietEnd
    ? t >= prefs.quietStart && t < prefs.quietEnd
    : t >= prefs.quietStart || t < prefs.quietEnd;
}
