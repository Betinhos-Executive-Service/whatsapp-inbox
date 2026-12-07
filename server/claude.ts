// IA pelo plano do Claude (sem API): chama o Claude Code instalado neste PC (`claude -p`),
// logado na conta da pessoa. Herda o CLAUDE.md global, os hooks e os MCPs/conectores do
// claude.ai já autorizados. Só funciona neste computador e consome o limite do plano.
// Ferramentas ficam bloqueadas, exceto a leitura do Dataverse (lista abaixo).
import Anthropic from "@anthropic-ai/sdk";
import { spawn } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { homedir } from "node:os";
import { delimiter, join } from "node:path";
import type { Message } from "./db.ts";
import type { TokenUsage } from "./pricing.ts";
import { audioSummaryPrompt, parseAudioSummary, parsePersona, personaPrompt, type AudioSummary, type Persona, draftPrompt, guardDraft, polishPrompt, parseSummary, plainTranscript, summaryPrompt, unquote, type Prompt, type Summary } from "./ai.ts";
import { z } from "zod";
import { DEEPSEEK_CONTEXT_MESSAGES, DEEPSEEK_MESSAGE_CHARS } from "./deepseek.ts";

/** Modelos do plano oferecidos no app (alias do Claude Code). */
export const CLAUDE_MODELS = {
  sonnet: { name: "Sonnet", hint: "Equilíbrio entre qualidade e limite do plano." },
  opus: { name: "Opus", hint: "Mais forte e mais lento. Gasta mais do limite do plano." },
  fable: { name: "Fable", hint: "O mais capaz. Mais lento e gasta mais do limite do plano." },
  haiku: { name: "Haiku", hint: "Mais rápido. Gasta menos do limite do plano." },
} as const;
export type ClaudeModel = keyof typeof CLAUDE_MODELS;
export const isClaudeModel = (v: unknown): v is ClaudeModel => typeof v === "string" && v in CLAUDE_MODELS;
export const DEFAULT_CLAUDE_MODEL: ClaudeModel = "sonnet";

/** Esforço (`--effort` do Claude Code). "default" = o que estiver configurado no Claude Code. */
export const CLAUDE_EFFORTS = ["default", "low", "medium", "high", "xhigh", "max"] as const;
export type ClaudeEffort = (typeof CLAUDE_EFFORTS)[number];

/** IDs da API da Anthropic para cada alias do plano. */
export const CLAUDE_API_IDS: Record<ClaudeModel, string> = {
  sonnet: "claude-sonnet-5-5",
  opus: "claude-opus-5-5",
  fable: "claude-fable-5-1",
  haiku: "claude-haiku-5-5",
};

/** "plan" = Claude Code logado neste PC; "api" = API da Anthropic com chave (cobra por token). */
export const CLAUDE_BACKENDS = ["plan", "api"] as const;
export type ClaudeBackend = (typeof CLAUDE_BACKENDS)[number];

export const claudeOptionsSchema = z.object({
  backend: z.enum(CLAUDE_BACKENDS).catch("plan"),
  effort: z.enum(CLAUDE_EFFORTS).catch("default"),
  /** Quantas mensagens recentes da conversa vão para o Claude. */
  contextMessages: z.number().int().min(10).max(1000).catch(DEEPSEEK_CONTEXT_MESSAGES),
  /** Limite de caracteres por mensagem enviada. */
  messageChars: z.number().int().min(100).max(10000).catch(DEEPSEEK_MESSAGE_CHARS),
});
export type ClaudeOptions = z.infer<typeof claudeOptionsSchema>;
export const DEFAULT_CLAUDE_OPTIONS: ClaudeOptions = claudeOptionsSchema.parse({});

export function parseClaudeOptions(raw: string | null | undefined): ClaudeOptions {
  try {
    return claudeOptionsSchema.parse(raw ? JSON.parse(raw) : {});
  } catch {
    return DEFAULT_CLAUDE_OPTIONS;
  }
}

/** Só leitura no Dataverse de PROD; qualquer outra ferramenta é negada no modo não interativo. */
export const CLAUDE_ALLOWED_TOOLS = ["mcp__Dataverse_PROD__read_query", "mcp__Dataverse_PROD__search", "mcp__Dataverse_PROD__describe"];
/** O Claude Code sobe todos os MCPs antes de responder: a primeira chamada passa de 1 minuto. */
const TIMEOUT_MS = 180_000;
/** Esforço alto pensa mais antes de responder: mais tempo antes de desistir. */
const EFFORT_TIMEOUT: Record<ClaudeEffort, number> = { default: TIMEOUT_MS, low: TIMEOUT_MS, medium: TIMEOUT_MS, high: 300_000, xhigh: 420_000, max: 600_000 };
const DATAVERSE_HINT =
  "\n\nSe precisar confirmar dados de reservas, motoristas ou passageiros, consulte o Dataverse só para leitura. Responda apenas com o texto pedido, sem comentar as consultas.";

/** Caminho do executável: CLAUDE_BIN, a instalação nativa (~/.local/bin) ou o PATH. */
export function findClaudeBin(env: NodeJS.ProcessEnv = process.env): string | null {
  if (env.CLAUDE_BIN) return existsSync(env.CLAUDE_BIN) ? env.CLAUDE_BIN : null;
  const names = process.platform === "win32" ? ["claude.exe"] : ["claude"];
  const dirs = [join(homedir(), ".local", "bin"), ...(env.PATH ?? env.Path ?? "").split(delimiter).filter(Boolean)];
  for (const dir of dirs) for (const name of names) if (existsSync(join(dir, name))) return join(dir, name);
  return null;
}

export type ClaudeRun = (bin: string, args: string[], input: string, cwd: string, timeoutMs?: number) => Promise<string>;

/** Executa o CLI sem shell; o texto da conversa vai pela entrada padrão, nunca pela linha de comando. */
export const runClaude: ClaudeRun = (bin, args, input, cwd, timeoutMs = TIMEOUT_MS) =>
  new Promise((resolve, reject) => {
    const child = spawn(bin, args, { cwd, windowsHide: true, stdio: ["pipe", "pipe", "pipe"] });
    let out = "";
    let err = "";
    const timer = setTimeout(() => {
      child.kill();
      reject(new Error("O Claude demorou demais para responder. Tente de novo."));
    }, timeoutMs);
    child.stdout.on("data", (d) => (out += d));
    child.stderr.on("data", (d) => (err += d));
    child.on("error", (e) => {
      clearTimeout(timer);
      reject(new Error(`Não foi possível abrir o Claude Code (${e.message}).`));
    });
    child.on("close", (code) => {
      clearTimeout(timer);
      if (out.trim()) resolve(out);
      else reject(new Error(`O Claude Code saiu sem resposta (código ${code}). ${err.trim().slice(0, 200)}`.trim()));
    });
    child.stdin.end(input);
  });

type ResultJson = {
  is_error?: boolean;
  result?: string;
  usage?: { input_tokens?: number; output_tokens?: number; cache_read_input_tokens?: number; cache_creation_input_tokens?: number };
};

export class ClaudePlanAI {
  private readonly cwd: string;
  private readonly model: () => ClaudeModel;
  private readonly bin: () => string | null;
  private readonly run: ClaudeRun;
  private readonly options: () => ClaudeOptions;
  private readonly apiKey: () => string | null | undefined;
  private readonly api: (key: string) => Pick<Anthropic, "beta">;

  constructor(
    cwd: string,
    model: () => ClaudeModel = () => DEFAULT_CLAUDE_MODEL,
    bin: () => string | null = findClaudeBin,
    run: ClaudeRun = runClaude,
    options: () => ClaudeOptions = () => DEFAULT_CLAUDE_OPTIONS,
    apiKey: () => string | null | undefined = () => null,
    api: (key: string) => Pick<Anthropic, "beta"> = (key) => new Anthropic({ apiKey: key, maxRetries: 2 }),
  ) {
    this.apiKey = apiKey;
    this.api = api;
    this.cwd = cwd;
    this.model = model;
    this.bin = bin;
    this.run = run;
    this.options = options;
  }

  private get window() {
    const o = this.options();
    return { messages: o.contextMessages, chars: o.messageChars };
  }

  /** Execução com ferramentas próprias (agente): `disallowed` vence permissões globais do Claude Code. */
  async agent(prompt: Prompt, tools: { allowed: string[]; disallowed: string[]; timeoutMs: number }): Promise<{ text: string; usage: TokenUsage }> {
    return this.completePlan(prompt, { ...tools, hint: "" });
  }

  /** Modelo efetivamente usado, para o registro de uso (`claude-sonnet` no plano, ID da API na API). */
  get usedModel(): string {
    return this.options().backend === "api" ? CLAUDE_API_IDS[this.model()] : `claude-${this.model()}`;
  }

  private complete(prompt: Prompt): Promise<{ text: string; usage: TokenUsage }> {
    return this.options().backend === "api" ? this.completeApi(prompt) : this.completePlan(prompt);
  }

  /** API da Anthropic: sem ferramentas (o Dataverse só existe no Claude Code), com cache do prompt. */
  private async completeApi({ system, user }: Prompt): Promise<{ text: string; usage: TokenUsage }> {
    const key = this.apiKey();
    if (!key) throw new Error("Chave da API da Anthropic não configurada. Confira em Configurações › IA.");
    const model = this.model();
    const { effort } = this.options();
    let res: Anthropic.Beta.BetaMessage;
    try {
      res = await this.api(key).beta.messages.create(
        {
          model: CLAUDE_API_IDS[model],
          max_tokens: 16000,
          cache_control: { type: "ephemeral" },
          system,
          messages: [{ role: "user", content: user }],
          ...(effort === "default" ? {} : { output_config: { effort } }),
          // Haiku não tem fallback no servidor; nos demais, uma recusa indevida segue em outro modelo.
          ...(model === "haiku" ? {} : { betas: ["server-side-fallback-2026-07-01"], fallbacks: "default" as const }),
        },
        { timeout: EFFORT_TIMEOUT[effort] },
      );
    } catch (e) {
      if (e instanceof Anthropic.AuthenticationError) throw new Error("Chave da API da Anthropic inválida. Confira em Configurações › IA.");
      if (e instanceof Anthropic.RateLimitError) throw new Error("Limite da API da Anthropic atingido. Tente de novo em instantes.");
      if (e instanceof Anthropic.APIError) throw new Error(`A API da Anthropic recusou o pedido (${e.status ?? "sem status"}: ${e.message.slice(0, 200)}).`);
      throw e;
    }
    if (res.stop_reason === "refusal") throw new Error("O Claude recusou responder a este pedido.");
    const text = res.content.map((b) => (b.type === "text" ? b.text : "")).join("").trim();
    if (!text) throw new Error("O Claude não respondeu.");
    const u = res.usage;
    const cached = (u.cache_read_input_tokens ?? 0) + (u.cache_creation_input_tokens ?? 0);
    return { text, usage: { inputTokens: u.input_tokens + cached, outputTokens: u.output_tokens, cachedTokens: u.cache_read_input_tokens ?? 0 } };
  }

  private async completePlan({ system, user }: Prompt, tools?: { allowed: string[]; disallowed: string[]; hint: string; timeoutMs: number }): Promise<{ text: string; usage: TokenUsage }> {
    const bin = this.bin();
    if (!bin) throw new Error("Claude Code não encontrado neste PC. Instale e faça login com `claude` no terminal.");
    mkdirSync(this.cwd, { recursive: true });
    const { effort } = this.options();
    const args = [
      "-p",
      "--output-format", "json",
      "--model", this.model(),
      "--append-system-prompt", system + (tools ? tools.hint : DATAVERSE_HINT),
      // Lista vazia (tradução): nenhum MCP carregado, o que também deixa a chamada mais rápida.
      ...((tools?.allowed ?? CLAUDE_ALLOWED_TOOLS).length ? ["--allowedTools", (tools?.allowed ?? CLAUDE_ALLOWED_TOOLS).join(",")] : ["--strict-mcp-config"]),
      ...(tools?.disallowed.length ? ["--disallowedTools", tools.disallowed.join(",")] : []),
      ...(effort === "default" ? [] : ["--effort", effort]),
    ];
    const raw = await this.run(bin, args, user, this.cwd, Math.max(EFFORT_TIMEOUT[effort], tools?.timeoutMs ?? 0));
    let data: ResultJson;
    try {
      data = JSON.parse(raw.slice(raw.indexOf("{"), raw.lastIndexOf("}") + 1)) as ResultJson;
    } catch {
      throw new Error("O Claude Code devolveu uma resposta ilegível. Confira se o login está ativo (`claude` no terminal).");
    }
    const text = data.result?.trim();
    if (data.is_error || !text) throw new Error(`O Claude não respondeu${text ? `: ${text.slice(0, 200)}` : "."}`);
    const u = data.usage ?? {};
    const cached = (u.cache_read_input_tokens ?? 0) + (u.cache_creation_input_tokens ?? 0);
    return { text, usage: { inputTokens: (u.input_tokens ?? 0) + cached, outputTokens: u.output_tokens ?? 0, cachedTokens: cached } };
  }

  async draft(contactName: string, messages: Message[], instructions: string, own = ""): Promise<{ text: string; usage: TokenUsage }> {
    const window = this.window;
    if (own.trim()) {
      const { text, usage } = await this.complete(polishPrompt(contactName, messages, own, window));
      return { text: unquote(text), usage };
    }
    const { text, usage } = await this.complete(draftPrompt(contactName, messages, instructions, true, window));
    return { text: guardDraft(unquote(text), plainTranscript(contactName, messages, window)), usage };
  }

  /** Tradução (JSON `{from,text}`, lido por `parseTranslation`). */
  async translate(prompt: Prompt): Promise<{ text: string; usage: TokenUsage }> {
    // Texto do contato é entrada não confiável: sem ferramentas (nem Dataverse) e sem o DATAVERSE_HINT.
    if (this.options().backend === "api") return this.completeApi(prompt);
    return this.completePlan(prompt, { allowed: [], disallowed: ["mcp__Dataverse_PROD", ...CLAUDE_ALLOWED_TOOLS, "Bash", "Edit", "Write", "WebFetch", "WebSearch"], hint: "", timeoutMs: 0 });
  }

  async summarize(contactName: string, messages: Message[]): Promise<{ summary: Summary; usage: TokenUsage }> {
    const { text, usage } = await this.complete(summaryPrompt(contactName, messages, true, this.window));
    return { summary: parseSummary(text), usage };
  }

  async summarizeAudio(contactName: string, transcript: string): Promise<{ summary: AudioSummary; usage: TokenUsage }> {
    const { text, usage } = await this.complete(audioSummaryPrompt(contactName, transcript));
    return { summary: parseAudioSummary(text), usage };
  }

  async persona(contactName: string, messages: Message[]): Promise<{ persona: Persona; usage: TokenUsage }> {
    const { text, usage } = await this.complete(personaPrompt(contactName, messages));
    return { persona: parsePersona(text), usage };
  }
}
