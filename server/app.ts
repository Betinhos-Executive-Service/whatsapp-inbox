import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync } from "node:fs";
import { createServer, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { saveContact } from "./contacts.ts";
import { incomingRouter } from "./incoming.ts";
import { Store, type Chat, type Label, type Message, type QuickReply, type Reminder } from "./db.ts";
import { createHandler } from "./http.ts";
import { cacheMedia, loadMedia } from "./media.ts";
import { appendRotated, DeliveryLog, stamp } from "./delivery-log.ts";
import { DEFAULT_INSTRUCTIONS, type Prompt } from "./ai.ts";
import { ClaudePlanAI, CLAUDE_API_IDS, CLAUDE_MODELS, DEFAULT_CLAUDE_MODEL, DEFAULT_CLAUDE_OPTIONS, findClaudeBin, isClaudeModel, parseClaudeOptions, runClaude, type ClaudeModel } from "./claude.ts";
import { addArgs, displayCommand, getArgs, isRegistered, removeArgs, type McpEntry } from "./mcp-register.ts";
import { renderVoucherPdf } from "./voucher.ts";
import { AGENT_TOOLS, AGENT_WINDOW, analysisSchema, analyzePrompt, parseOutcome, scheduleSchema, schedulePrompt, type AgentStep, type Analysis, type Scheduled } from "./agent.ts";
import { PhotoCache } from "./photos.ts";
import { cachedAudioSummary, cachedTranscript, saveAudioSummary, saveTranscript, transcribeAudio } from "./groq.ts";
import { PERSONA_WINDOW, type AudioSummary, type PersonaRecord } from "./ai.ts";
import { cachedTranslation, dominantLanguage, DEFAULT_LANGUAGE, isLanguage, LANGUAGES, parseTranslation, saveTranslation, shouldTranslate, translateIncomingPrompt, translateOutgoingPrompt } from "./translate.ts";
import { DeepSeekAI, DEEPSEEK_MODELS, DEFAULT_DEEPSEEK_MODEL, DEFAULT_DEEPSEEK_OPTIONS, isDeepSeekModel, parseDeepSeekOptions, type DeepSeekModel } from "./deepseek.ts";
import { readPrefs, savePrefs, type Prefs } from "./prefs.ts";
import { DEFAULT_USD_BRL, estimateCostUsd, type Provider as UsageProvider, type TokenUsage, type UsageKind } from "./pricing.ts";
import { JEV_MODEL, type Jev } from "./jev.ts";
import type { ConnectionState, OutgoingFile, WhatsApp } from "./whatsapp.ts";
import { FORWARDED_MANY, type MediaRef } from "./text.ts";
import { exportFileName, renderExport } from "./export.ts";
import { zipSync } from "./zip.ts";
import { writeFile } from "node:fs/promises";
import { aplicarPatch, criarVigilancia, lerConfig, type PatchVigilancia, type StatusVigilancia } from "./vigilancia/index.ts";
import { MODELO as MODELO_VIGILANCIA } from "./vigilancia/mensagem.ts";
import type { Vigilancia } from "./vigilancia/job.ts";

// A libsignal (dependência do Baileys) escreve no console o conteúdo das sessões
// criptográficas ("Closing session: SessionEntry {...}"). Isso não pode ir para log.
const LIBSIGNAL_NOISE = /^(Closing session|Opening session|Removing old closed session|Session already|Closing open session|Decrypted message with closed session|Migrating session)/;
for (const level of ["info", "warn", "log"] as const) {
  const original = console[level].bind(console);
  console[level] = (...args: unknown[]) => {
    if (typeof args[0] === "string" && LIBSIGNAL_NOISE.test(args[0])) return;
    original(...args);
  };
}

export type AppOptions = {
  dataDir: string;
  distDir: string;
  /** 0 = porta livre escolhida pelo sistema (app desktop). */
  port: number;
  /** Só para testar a interface sem WhatsApp. */
  waDisabled?: boolean;
  /** Mensagem recebida ao vivo (não histórico), para notificação do app. */
  onIncoming?: (chat: Chat, message: Message) => void;
  /** Preferências mudaram (e uma vez ao iniciar): o app desktop aplica inicialização etc. */
  onPrefs?: (prefs: Prefs) => void;
  /** Lembrete venceu: o app desktop mostra a notificação. */
  onReminder?: (chat: Chat, reminder: Reminder) => void;
  /** Conversa marcada como lida (na página ou pelo toast): o app desktop zera a notificação. */
  onRead?: (jid: string) => void;
  /** Conexão do WhatsApp mudou (QR, conectado…): o app desktop mostra no seletor de contas. */
  onConnection?: (state: ConnectionState) => void;
  /** Como o Claude Code deve abrir o servidor MCP deste app (sem isso, o registro fica indisponível). */
  mcpEntry?: McpEntry;
  /** Arquivo de descoberta (porta + token) que o processo MCP lê; só informativo aqui. */
  mcpFile?: string;
};

/** Configurações copiáveis entre contas: nunca conversas, número conectado ou auth. */
export type SettingsSnapshot = { settings: [key: string, value: string][]; labels: Label[]; quickReplies: QuickReply[] };

export type RunningApp = {
  port: number;
  /** Segredo desta execução para processos locais (servidor MCP) chamarem a API. */
  token: string;
  prefs: () => Prefs;
  send: (jid: string, text: string) => Promise<void>;
  markRead: (jid: string) => Promise<void>;
  avatar: (jid: string) => Promise<Buffer | null>;
  connection: () => ConnectionState;
  /** Volta da suspensão do computador: reconecta o WhatsApp na hora. */
  wake: () => void;
  logout: () => Promise<void>;
  exportSettings: () => SettingsSnapshot;
  importSettings: (snapshot: SettingsSnapshot) => void;
  close: () => Promise<void>;
};

/** O `claude` colore o erro no terminal; na tela só o texto. */
const rethrowPlain = (e: Error): never => {
  throw new Error(e.message.replace(/\u001b\[[0-9;]*m/g, ""));
};

// Estado do número conectado: não vai junto ao copiar configurações para outra conta.
// "poll_lid…" (endereço das enquetes) também é do número: filtrado pelo prefixo.
const PER_NUMBER_SETTINGS = new Set(["account", "contacts_backfill", "wa_version"]);

export async function startApp(options: AppOptions): Promise<RunningApp> {
  mkdirSync(options.dataDir, { recursive: true });
  const store = new Store(join(options.dataDir, "inbox.db"));
  // Cada tentativa de envio (confirmada ou não) fica em texto, para conferir o que de fato saiu.
  const deliveryLog = new DeliveryLog(join(options.dataDir, "envios.log"));
  /** Quedas, reconexões, fila offline e mensagens que não decifraram: para entender mensagem que não chegou. */
  const connectionLog = join(options.dataDir, "conexao.log");
  const disabled = !!options.waDisabled;
  let port = options.port;

  // Baileys e Jev levam ~2,5 s para carregar. A interface sobe antes; eles chegam em seguida.
  let wa: WhatsApp | null = null;
  let jevInstance: Promise<Jev> | null = null;
  const getJev = () => (jevInstance ??= import("./jev.ts").then((m) => new m.Jev()));
  const bootingState: ConnectionState = { status: "iniciando", qr: null, me: null, error: null };

  // ---- eventos ao vivo (SSE)

  const clients = new Set<ServerResponse>();
  function broadcast(event: string, data: unknown) {
    const payload = `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
    for (const res of clients) res.write(payload);
  }
  const heartbeat = setInterval(() => broadcast("ping", Date.now()), 25000);
  heartbeat.unref();

  // ---- lembretes: confere a cada 30 s (e logo ao abrir, para os que venceram com o app fechado)

  function fireReminders() {
    for (const { chat, reminder } of store.fireDueReminders()) {
      broadcast("chat", chat);
      broadcast("reminder", { chat, reminder });
      options.onReminder?.(chat, reminder);
    }
    // Conversa adiada que venceu avisa como um lembrete.
    const now = Date.now();
    for (const chat of store.wakeSnoozed(now)) {
      const reminder = { id: 0, chatJid: chat.jid, dueAt: now, text: "Conversa adiada voltou para Abertas.", firedAt: now };
      broadcast("chat", chat);
      broadcast("reminder", { chat, reminder });
      options.onReminder?.(chat, reminder);
    }
  }
  const reminderTimer = setInterval(fireReminders, 30000);
  reminderTimer.unref();

  // ---- IA: DeepSeek (nuvem, padrão) ou Claude pelo plano (Claude Code deste PC)

  const deepseekModel = (): DeepSeekModel => {
    const saved = store.getSetting("deepseek_model");
    return isDeepSeekModel(saved) ? saved : DEFAULT_DEEPSEEK_MODEL;
  };
  const deepseekOptions = () => parseDeepSeekOptions(store.getSetting("deepseek_options"));
  const deepseek = new DeepSeekAI(fetch, deepseekModel, deepseekOptions);
  const deepseekKey = () => process.env.DEEPSEEK_API_KEY || store.getSetting("deepseek_api_key");
  const anthropicKey = () => process.env.ANTHROPIC_API_KEY || store.getSetting("anthropic_api_key");
  const groqKey = () => process.env.GROQ_API_KEY || store.getSetting("groq_api_key");
  const autoTranscribeAll = () => store.getSetting("auto_transcribe") === "1";
  /** A escolha da conversa vale mais que a global. */
  const shouldAutoTranscribe = (chat: Chat) => !!groqKey() && (chat.autoTranscribe ? chat.autoTranscribe === "on" : autoTranscribeAll());
  /** Idioma padrão (ISO 639-1): as recebidas vão para ele e o campo de mensagem traduz a partir dele. */
  const translateLang = (): string => {
    const saved = store.getSetting("translate_lang");
    return isLanguage(saved) ? saved : DEFAULT_LANGUAGE;
  };
  /** Ligada por padrão: só "0" desliga. */
  const autoTranslateAll = () => store.getSetting("auto_translate") !== "0";
  /** A escolha da conversa vale mais que a global. */
  const shouldAutoTranslate = (chat: Chat) => (chat.autoTranslate ? chat.autoTranslate === "on" : autoTranslateAll());
  const claudeModel = (): ClaudeModel => {
    const saved = store.getSetting("claude_model");
    return isClaudeModel(saved) ? saved : DEFAULT_CLAUDE_MODEL;
  };
  const claudeOptions = () => parseClaudeOptions(store.getSetting("claude_options"));
  // Pasta própria: a pessoa pode pôr ali um CLAUDE.md só de atendimento.
  const claude = new ClaudePlanAI(join(options.dataDir, "claude"), claudeModel, findClaudeBin, runClaude, claudeOptions, anthropicKey);
  type Provider = "deepseek" | "claude";
  // "local" salvo de versões antigas (IA offline removida) cai na DeepSeek.
  const provider = (): Provider => (store.getSetting("ai_provider") === "claude" ? "claude" : "deepseek");

  /** IA do resumo (conversa e áudio): "same" segue a do rascunho. */
  type SummaryChoice = { provider: "same" | Provider; deepseekModel: DeepSeekModel; claudeModel: ClaudeModel };
  const summaryChoice = (): SummaryChoice => {
    let raw: Partial<SummaryChoice> = {};
    try {
      raw = JSON.parse(store.getSetting("summary_ai") ?? "{}") as Partial<SummaryChoice>;
    } catch {
      raw = {};
    }
    return {
      provider: raw.provider === "deepseek" || raw.provider === "claude" ? raw.provider : "same",
      deepseekModel: isDeepSeekModel(raw.deepseekModel) ? raw.deepseekModel : deepseekModel(),
      claudeModel: isClaudeModel(raw.claudeModel) ? raw.claudeModel : claudeModel(),
    };
  };
  /** Quem resume de fato, e com qual modelo. */
  const summaryTarget = (): { provider: Provider; model: string } => {
    const c = summaryChoice();
    if (c.provider === "same") return provider() === "claude" ? { provider: "claude", model: claudeModel() } : { provider: "deepseek", model: deepseekModel() };
    return c.provider === "claude" ? { provider: "claude", model: c.claudeModel } : { provider: "deepseek", model: c.deepseekModel };
  };
  const summaryDeepseek = new DeepSeekAI(fetch, () => summaryTarget().model as DeepSeekModel, deepseekOptions);
  const summaryClaude = new ClaudePlanAI(join(options.dataDir, "claude"), () => summaryTarget().model as ClaudeModel, findClaudeBin, runClaude, claudeOptions, anthropicKey);

  const aiInstructions = () => store.getSetting("ai_instructions") || DEFAULT_INSTRUCTIONS;
  const aiState = () => ({
    provider: provider(),
    deepseek: {
      configured: !!deepseekKey(),
      fromEnv: !!process.env.DEEPSEEK_API_KEY,
      model: deepseekModel(),
      models: (Object.keys(DEEPSEEK_MODELS) as DeepSeekModel[]).map((id) => ({ id, ...DEEPSEEK_MODELS[id] })),
      options: deepseekOptions(),
      defaults: DEFAULT_DEEPSEEK_OPTIONS,
    },
    claude: {
      configured: claudeOptions().backend === "api" ? !!anthropicKey() : !!findClaudeBin(),
      planFound: !!findClaudeBin(),
      apiConfigured: !!anthropicKey(),
      apiFromEnv: !!process.env.ANTHROPIC_API_KEY,
      model: claudeModel(),
      models: (Object.keys(CLAUDE_MODELS) as ClaudeModel[]).map((id) => ({ id, ...CLAUDE_MODELS[id] })),
      folder: join(options.dataDir, "claude"),
      options: claudeOptions(),
      defaults: DEFAULT_CLAUDE_OPTIONS,
    },
    jev: { contextMessages: jevContext() },
    summary: summaryChoice(),
    instructions: aiInstructions(),
    customInstructions: !!store.getSetting("ai_instructions"),
  });
  // ---- gastos com IA: cada chamada (inclusive falha) entra no painel de gastos

  const usdBrl = () => Number(store.getSetting("usd_brl")) || DEFAULT_USD_BRL;
  const claudeUsageModel = (alias: string) => (claudeOptions().backend === "api" && isClaudeModel(alias) ? CLAUDE_API_IDS[alias] : `claude-${alias}`);
  type UsageExtra = { label?: string; confidence?: number; needsReply?: number; urgent?: number; model?: string };
  function recordUsage(provider: UsageProvider, kind: UsageKind, jid: string | null, usage: TokenUsage | null, extra: UsageExtra = {}) {
    const at = Date.now();
    const u = usage ?? { inputTokens: 0, outputTokens: 0, cachedTokens: 0 };
    const model = extra.model ? (provider === "claude" ? claudeUsageModel(extra.model) : extra.model) : provider === "deepseek" ? deepseekModel() : provider === "claude" ? claudeUsageModel(claudeModel()) : provider === "jev" ? JEV_MODEL : provider;
    store.recordAiUsage({
      at, provider, kind, chatJid: jid, model,
      usage: u, costUsd: estimateCostUsd(provider, u, new Date(at), model),
      label: extra.label ?? null, confidence: extra.confidence ?? null, needsReply: extra.needsReply ?? null, urgent: extra.urgent ?? null,
      ok: usage !== null,
    });
    const chat = jid ? store.getChat(jid) : null;
    if (chat) broadcast("chat", chat);
  }
  /** Executa a geração e registra tokens; em falha registra a chamada sem tokens e repassa o erro. */
  async function tracked<T>(provider: UsageProvider, kind: UsageKind, jid: string, fn: () => Promise<{ usage: TokenUsage } & T>, model?: string): Promise<T> {
    try {
      const out = await fn();
      recordUsage(provider, kind, jid, out.usage, { model });
      return out;
    } catch (error) {
      recordUsage(provider, kind, jid, null, { model });
      throw error;
    }
  }

  // ---- vigilância da operação: a cada N min cruza OS, frota e rota e avisa o grupo só em risco

  let vigilancia: Vigilancia | null = null;
  const enviarVigilancia = async (jid: string, texto: string): Promise<string | null> => {
    if (!wa || wa.state.status !== "conectado") return null;
    return wa.send(jid, texto);
  };
  /** Grava direto (sem `recordUsage`): o modelo já é o ID da API e não passa por `claudeUsageModel`. */
  const registrarUsoVigilancia = (usage: TokenUsage | null, ok: boolean) => {
    store.recordAiUsage({
      at: Date.now(), provider: "claude", kind: "vigilancia", chatJid: store.getSetting("vigilancia_grupo_jid"), model: MODELO_VIGILANCIA,
      usage: usage ?? { inputTokens: 0, outputTokens: 0, cachedTokens: 0 },
      costUsd: usage ? estimateCostUsd("claude", usage, new Date(), MODELO_VIGILANCIA) : 0,
      label: null, confidence: null, needsReply: null, urgent: null, ok,
    });
  };
  /** Remontagens em sequência: duas chamadas próximas não deixam instância órfã com timer ativo. */
  let remontagem: Promise<void> = Promise.resolve();
  function montarVigilancia(): Promise<void> {
    remontagem = remontagem.catch(() => undefined).then(async () => {
      await vigilancia?.parar();
      vigilancia = criarVigilancia({
        store,
        env: process.env,
        anthropicKey,
        enviar: enviarVigilancia,
        conectado: () => wa?.state.status === "conectado",
        registrarUso: registrarUsoVigilancia,
        log: (m) => console.warn(m),
      });
      if (vigilancia && store.getSetting("vigilancia_ativa") === "1") vigilancia.iniciar();
    });
    return remontagem;
  }
  const vigilanciaStatus = (): StatusVigilancia => {
    const c = lerConfig((k) => store.getSetting(k), process.env);
    return {
      ativa: c.ativa,
      emExecucao: !!vigilancia?.emExecucao(),
      faltando: c.faltando,
      grupoJid: c.valores.grupoJid,
      grupos: store.listChats().filter((ch) => ch.isGroup).map((ch) => ({ jid: ch.jid, name: ch.name })),
      margemMin: c.valores.margemMin,
      janelaMin: c.valores.janelaMin,
      cadenciaMin: c.valores.cadenciaMin,
      ensaio: c.valores.ensaio,
      segredos: { anthropic: !!anthropicKey(), dataverse: !!c.dataverse, infleet: !!c.infleetToken, tomtom: !!c.tomtomKey },
      ultimo: vigilancia?.ultimo() ?? null,
    };
  };
  async function vigilanciaSalvar(patch: PatchVigilancia): Promise<StatusVigilancia> {
    aplicarPatch((k, v) => store.setSetting(k, v), patch);
    await montarVigilancia();
    return vigilanciaStatus();
  }
  async function vigilanciaCiclo() {
    if (!vigilancia) throw new Error(`Vigilância sem configuração: ${lerConfig((k) => store.getSetting(k), process.env).faltando.join(", ")}.`);
    return vigilancia.ciclo();
  }
  montarVigilancia().catch((e: unknown) => console.warn(`Vigilância: falha ao montar: ${e instanceof Error ? e.message : String(e)}`));

  const requireDeepseekKey = () => {
    const key = deepseekKey();
    if (!key) throw new Error("Cole a chave da DeepSeek em Configurações › IA.");
    return key;
  };
  /** Áudio já transcrito entra no contexto da IA como texto ("[Áudio] ..."), não só como "[Áudio]". */
  async function withTranscripts(jid: string, messages: Message[]): Promise<Message[]> {
    const dir = join(options.dataDir, "transcripts");
    return Promise.all(
      messages.map(async (m) => {
        if (m.media?.type !== "audio") return m;
        const text = await cachedTranscript(dir, jid, m.id);
        return text?.trim() ? { ...m, kind: "text", text: `[Áudio] ${text.trim()}` } : m;
      }),
    );
  }
  const chatOrThrow = async (jid: string, who: Provider = provider()) => {
    const chat = store.getChat(jid);
    if (!chat) throw new Error("Conversa não encontrada.");
    // Cada IA recebe a sua janela de mensagens (Configurações › IA).
    const window = who === "claude" ? claudeOptions().contextMessages : deepseekOptions().contextMessages;
    const messages = await withTranscripts(jid, store.listMessages(jid, null, window));
    if (!messages.some((m) => m.kind === "text")) throw new Error("A conversa não tem texto suficiente.");
    return { chat, messages };
  };

  // ---- servidor MCP no Claude Code deste PC

  /** `claude mcp get` sai com erro quando o servidor não existe: runClaude rejeita → não registrado. */
  const mcpRegistered = (bin: string) => runClaude(bin, getArgs(), "", options.dataDir, 30_000).then((out) => isRegistered(out, true), () => false);
  async function registerMcp() {
    const bin = findClaudeBin();
    if (!bin) throw new Error("Claude Code não encontrado neste PC. Instale e faça login com `claude` no terminal.");
    if (!options.mcpEntry) throw new Error("Registro indisponível neste modo de execução.");
    // Registrar de novo por cima dá erro no Claude Code: remove antes (ignora se não existia).
    await runClaude(bin, removeArgs(), "", options.dataDir, 30_000).catch(() => undefined);
    await runClaude(bin, addArgs(options.mcpEntry), "", options.dataDir, 30_000).catch(rethrowPlain);
  }

  // ---- agente do botão Claude: analisa a conversa (só leitura) e, com o OK da pessoa, agenda

  type AgentJob = {
    jid: string;
    step: AgentStep;
    status: "rodando" | "pronto" | "erro";
    startedAt: number;
    finishedAt: number | null;
    analysis: Analysis | null;
    scheduled: Scheduled | null;
    error: string | null;
  };
  const agentJobs = new Map<string, AgentJob>();
  const setAgentJob = (job: AgentJob) => {
    agentJobs.set(job.jid, job);
    broadcast("agent", { jid: job.jid, job });
  };

  function startAgent(jid: string, step: AgentStep): AgentJob {
    // Desligado em Configurações: o servidor também recusa (não só a tela esconde o botão), pelo app ou pelo MCP.
    if (!readPrefs(store).useClaudeAgent) throw new Error("O botão Claude está desligado em Configurações › Geral › Funções.");
    const chat = store.getChat(jid);
    if (!chat) throw new Error("Conversa não encontrada.");
    const current = agentJobs.get(jid);
    if (current?.status === "rodando") throw new Error("O Claude já está trabalhando nesta conversa.");
    // Agendar só com a análise que a pessoa acabou de conferir na tela.
    const analysis = step === "agendar" && current?.step === "analisar" && current.status === "pronto" ? current.analysis : null;
    if (step === "agendar" && (analysis?.resultado !== "pronto" && analysis?.resultado !== "ja_existia")) throw new Error("Peça ao Claude para analisar a conversa antes de agendar.");
    const job: AgentJob = { jid, step, status: "rodando", startedAt: Date.now(), finishedAt: null, analysis, scheduled: null, error: null };
    setAgentJob(job);
    void (async () => {
      try {
        const bin = findClaudeBin();
        if (!bin) throw new Error("Claude Code não encontrado neste PC. Instale e faça login com `claude` no terminal.");
        // O agente lê e propõe pela conversa com o MCP deste app: registra se ainda não estiver.
        if (!(await mcpRegistered(bin))) await registerMcp();
        if (step === "analisar") {
          const messages = await withTranscripts(jid, store.listMessages(jid, null, AGENT_WINDOW.messages));
          const { text } = await claude.agent(analyzePrompt(chat, messages), AGENT_TOOLS.analisar);
          setAgentJob({ ...job, status: "pronto", finishedAt: Date.now(), analysis: parseOutcome(analysisSchema, text) });
        } else {
          const { text } = await claude.agent(schedulePrompt(chat, analysis!), AGENT_TOOLS.agendar);
          setAgentJob({ ...job, status: "pronto", finishedAt: Date.now(), scheduled: parseOutcome(scheduleSchema, text) });
        }
      } catch (error) {
        setAgentJob({ ...job, status: "erro", finishedAt: Date.now(), error: error instanceof Error ? error.message : String(error) });
      }
    })();
    return job;
  }

  // ---- Jev

  const jevKey = () => process.env.JEV_API_KEY || store.getSetting("jev_api_key");
  /** Mensagens enviadas ao Jev na classificação (10 a 100). */
  const jevContext = () => {
    const n = Number(store.getSetting("jev_context"));
    return Number.isInteger(n) && n >= 10 && n <= 100 ? n : 30;
  };
  const autoClassify = () => store.getSetting("auto_classify") !== "0";
  /** Quem classifica: Jev (padrão quando há chave) ou DeepSeek. Sem chave do escolhido, cai no outro. */
  type Classifier = "jev" | "deepseek";
  const classifier = (): Classifier => {
    const saved = store.getSetting("classify_provider");
    const wanted: Classifier = saved === "deepseek" ? "deepseek" : "jev";
    if (wanted === "jev" && !jevKey() && deepseekKey()) return "deepseek";
    if (wanted === "deepseek" && !deepseekKey() && jevKey()) return "jev";
    return wanted;
  };
  const classifierKey = () => (classifier() === "jev" ? jevKey() : deepseekKey());
  const classifierName = () => (classifier() === "jev" ? "Jev" : "DeepSeek");

  let queue = Promise.resolve();
  const pending = new Map<string, NodeJS.Timeout>();

  function classify(jid: string): Promise<Chat | null> {
    const run = queue.then(async () => {
      const which = classifier();
      const key = classifierKey();
      if (!readPrefs(store).useAiClassify) throw new Error("A classificação por IA está desligada em Configurações › Geral › Funções.");
      if (!key) throw new Error("Configure a chave do Jev ou da DeepSeek em Configurações › IA.");
      const chat = store.getChat(jid);
      if (!chat) throw new Error("Conversa não encontrada.");
      try {
        const messages = await withTranscripts(jid, store.listMessages(jid, null, which === "deepseek" ? deepseekOptions().contextMessages : jevContext()));
        const { result, usage } =
          which === "jev"
            ? await (await getJev()).classify(key, chat.name, messages, store.listLabels(), store.labelExamples(jid), jevContext(), chat.isGroup)
            : await deepseek.classify(key, chat.name, messages, store.listLabels(), store.labelExamples(jid), chat.isGroup);
        recordUsage(which, "classificar", jid, usage, result);
        return store.saveClassification(jid, result);
      } catch (error) {
        const message = `${classifierName()} não classificou: ${error instanceof Error ? error.message : String(error)}`;
        recordUsage(which, "classificar", jid, null);
        store.saveClassificationError(jid, message);
        throw new Error(message);
      } finally {
        const updated = store.getChat(jid);
        if (updated) broadcast("chat", updated);
      }
    });
    queue = run.then(() => undefined, () => undefined);
    return run;
  }

  /** Espera a pessoa terminar de mandar mensagens antes de classificar (uma chamada por rajada). */
  function scheduleClassify(jid: string) {
    if (!classifierKey() || !autoClassify() || !readPrefs(store).useAiClassify) return;
    clearTimeout(pending.get(jid));
    pending.set(
      jid,
      setTimeout(() => {
        pending.delete(jid);
        classify(jid).catch(() => undefined);
      }, 15000),
    );
  }

  // ---- WhatsApp → interface

  const publicState = () => ({
    connection: disabled
      ? { status: "desconectado", qr: null, me: null, error: "WhatsApp desligado (WA_DISABLED=1)." }
      : (wa?.state ?? bootingState),
    jev: { configured: !!jevKey(), fromEnv: !!process.env.JEV_API_KEY, autoClassify: autoClassify() },
    classifier: { provider: classifier(), configured: !!classifierKey(), deepseekConfigured: !!deepseekKey() },
    translate: { lang: translateLang(), auto: autoTranslateAll(), languages: LANGUAGES },
    groq: { configured: !!groqKey(), fromEnv: !!process.env.GROQ_API_KEY, autoTranscribe: autoTranscribeAll(), autoSummarize: autoSummarize() },
    prefs: readPrefs(store),
    labels: store.listLabels(),
  });

  /** Há IA pronta para traduzir (a mesma do rascunho)? */
  const aiReady = () => (provider() === "claude" ? (claudeOptions().backend === "api" ? !!anthropicKey() : !!findClaudeBin()) : !!deepseekKey());
  const translationsDir = () => join(options.dataDir, "translations");
  /** Roda o prompt na IA do rascunho e devolve o JSON bruto. */
  async function runTranslate(jid: string, prompt: Prompt): Promise<string> {
    const p = provider();
    const { text } = await tracked(p, "traduzir", jid, () => (p === "claude" ? claude.translate(prompt) : deepseek.translate(requireDeepseekKey(), prompt)));
    return text;
  }

  /** Traduz a mensagem recebida para o idioma padrão (cache em disco); a tela acompanha pelo evento "translation". */
  async function autoTranslate(chat: Chat, message: Message, ai: boolean): Promise<void> {
    if (!ai || !shouldAutoTranslate(chat) || !aiReady()) return;
    const to = translateLang();
    try {
      const cached = await cachedTranslation(translationsDir(), chat.jid, message.id);
      if (cached && cached.to === to) {
        if (cached.text) broadcast("translation", { chatJid: chat.jid, id: message.id, from: cached.from, text: cached.text });
        return;
      }
      if (!shouldTranslate(message.text, to)) return;
      const parsed = parseTranslation(await runTranslate(chat.jid, translateIncomingPrompt(message.text, to)));
      // Já estava no idioma padrão: guarda "não precisa" (texto vazio) para não chamar a IA de novo.
      const text = parsed.from === to ? "" : parsed.text;
      await saveTranslation(translationsDir(), chat.jid, message.id, { from: parsed.from, to, text });
      if (text) broadcast("translation", { chatJid: chat.jid, id: message.id, from: parsed.from, text });
    } catch (error) {
      console.warn(`Tradução automática falhou: ${(error as Error).message}`);
    }
  }

  /** Idioma da conversa: o fixado, ou o das últimas recebidas do contato, ou o padrão. */
  function chatLanguage(jid: string): { lang: string; fixed: boolean } {
    const fixed = store.getChat(jid)?.translateLang;
    if (fixed && isLanguage(fixed)) return { lang: fixed, fixed: true };
    const received = store
      .listMessages(jid, null, 60)
      .filter((m) => !m.fromMe && m.kind === "text" && !m.media && m.text.trim())
      .slice(-10)
      .map((m) => m.text);
    return { lang: dominantLanguage(received) ?? translateLang(), fixed: false };
  }

  /** Transcrição automática do áudio e, se longo, o resumo; a tela acompanha pelos eventos. */
  function autoTranscribe(chat: Chat, message: Message): Promise<void> {
    const ref = { chatJid: chat.jid, id: message.id };
    return transcribe(chat.jid, message.id)
      .then(async (text) => {
        broadcast("transcript", { ...ref, text });
        if (!text.trim() || !autoSummarize() || (message.media?.seconds ?? 0) < AUTO_SUMMARY_SECONDS) return;
        broadcast("audio-status", { ...ref, state: "summarizing" });
        try {
          broadcast("audio-summary", { ...ref, summary: await summarizeAudio(chat.jid, message.id) });
        } catch (error) {
          broadcast("audio-status", { ...ref, state: "idle" });
          console.warn(`Resumo automático falhou: ${(error as Error).message}`);
        }
      })
      .catch((error: Error) => console.warn(`Transcrição automática falhou: ${error.message}`));
  }

  /** Classificação, áudio e notificação das mensagens recebidas; as da fila offline esperam o fim dela (ver incoming.ts). */
  const incoming = incomingRouter({
    classify: scheduleClassify,
    text: autoTranslate,
    audio: (chat, message, ai) =>
      Promise.all([readMedia(chat.jid, message.id).catch(() => undefined), ai && shouldAutoTranscribe(chat) ? autoTranscribe(chat, message) : undefined]),
    // Silenciada ou mantida no arquivo: chega e conta como não lida, só não avisa (como no WhatsApp).
    notify: (chat, message) => {
      if (!chat.archived && (!chat.mutedUntil || chat.mutedUntil <= Date.now())) options.onIncoming?.(chat, message);
    },
    syncing: () => !!wa?.state.syncing,
  });

  async function startWhatsApp() {
    const { WhatsApp } = await import("./whatsapp.ts");
    const client = new WhatsApp(store, join(options.dataDir, "auth"));
    client.on("connection", (s) => {
      broadcast("connection", s);
      options.onConnection?.(s);
      incoming.connection(s);
    });
    client.on("chat", (chat) => broadcast("chat", chat));
    client.on("read", (chat) => {
      broadcast("chat", chat);
      options.onRead?.(chat.jid);
    });
    client.on("update", (u) => broadcast("update", u));
    client.on("remove", (r) => broadcast("remove", r));
    client.on("delivery", (entry) => deliveryLog.record(entry));
    client.on("diag", (line) => appendRotated(connectionLog, `${stamp()}  ${line}`));
    client.on("presence", (p) => broadcast("presence", p));
    client.on("reload", () => broadcast("reload", null));
    client.on("message", (event) => {
      // Reenvio que trocou o aviso: a tela já recebeu o "update"; outro "message" contaria de novo em "novas abaixo".
      if (!event.filled) broadcast("message", { message: event.message, chat: event.chat });
      // Fila offline (app reaberto): entra como não lida, sem notificação por mensagem que já passou.
      incoming.message(event);
    });
    wa = client;
    await client.start();
  }

  function connected(): WhatsApp {
    if (!wa) throw new Error("O WhatsApp ainda está iniciando. Tente de novo em instantes.");
    return wa;
  }

  /**
   * `recover`: se a mídia expirou no WhatsApp, pede ao celular para reenviar. Só quando alguém abre
   * a mídia na tela; export e pré-download não esperam o celular.
   */
  async function readMedia(jid: string, id: string, recover = false) {
    const ref = store.getMediaRef(jid, id);
    if (!ref) throw new Error("Esta mensagem não tem mídia salva. Mídias recebidas antes desta versão não podem ser abertas.");
    const reupload = recover && wa ? (media: MediaRef) => connected().reuploadMedia(jid, id, media) : undefined;
    return loadMedia(join(options.dataDir, "media"), jid, id, ref, reupload);
  }

  /** Texto do áudio: do cache, ou transcreve na Groq e guarda. */
  async function transcribe(jid: string, id: string): Promise<string> {
    const dir = join(options.dataDir, "transcripts");
    const cached = await cachedTranscript(dir, jid, id);
    if (cached !== null) return cached;
    const key = groqKey();
    if (!key) throw new Error("Configure a chave da Groq em Configurações › IA para transcrever áudios.");
    const file = await readMedia(jid, id);
    if (!file.mimetype.startsWith("audio/")) throw new Error("Esta mensagem não é um áudio.");
    const text = await transcribeAudio(fetch, key, file.body, file.mimetype);
    await saveTranscript(dir, jid, id, text);
    return text;
  }

  /** Resumo organizado do áudio (assunto, pontos, tratativa e prioridade), pela IA escolhida para resumo. */
  async function summarizeAudio(jid: string, id: string, force = false): Promise<AudioSummary> {
    const dir = join(options.dataDir, "transcripts");
    const cached = force ? null : await cachedAudioSummary<AudioSummary>(dir, jid, id);
    if (cached) return cached;
    const transcript = await transcribe(jid, id);
    if (!transcript.trim()) throw new Error("O áudio não tem fala reconhecida para resumir.");
    const name = store.getChat(jid)?.name ?? "o contato";
    const target = summaryTarget();
    const { summary } = await tracked(
      target.provider,
      "resumo",
      jid,
      () => (target.provider === "claude" ? summaryClaude.summarizeAudio(name, transcript) : summaryDeepseek.summarizeAudio(requireDeepseekKey(), name, transcript)),
      target.model,
    );
    await saveAudioSummary(dir, jid, id, summary);
    applyAudioSummary(jid, id, summary);
    return summary;
  }

  /** O resumo vira prévia da conversa ("Áudio: assunto") e, se for alta, sobe a prioridade da conversa. */
  function applyAudioSummary(jid: string, id: string, summary: AudioSummary) {
    store.setAudioPreview(jid, id, `Áudio: ${summary.assunto}`);
    if (summary.prioridade === "alta" && !store.raisePriority(jid, summary.motivo || `Áudio: ${summary.assunto}`)) scheduleClassify(jid);
    const chat = store.getChat(jid);
    if (chat) broadcast("chat", chat);
  }

  const autoSummarize = () => store.getSetting("auto_summarize") === "1";
  /** Áudio curto não ganha resumo automático: a transcrição já basta. */
  const AUTO_SUMMARY_SECONDS = 15;

  async function sendMedia(jid: string, file: OutgoingFile, quotedId?: string, forwardingScore?: number) {
    const id = await connected().sendMedia(jid, file, { quoted: quotedId ? store.messageKey(jid, quotedId) : null, forwardingScore });
    // Visualização única não fica no histórico; não guarda cópia local.
    if (id && !file.viewOnce) await cacheMedia(join(options.dataDir, "media"), jid, id, file.ptt ? "audio/ogg" : file.mimetype, file.body).catch(() => undefined);
  }

  /** Álbum: fotos/vídeos agrupados no celular do destinatário; cada mídia enviada ganha cópia local. */
  async function sendAlbum(jid: string, files: OutgoingFile[], quotedId?: string) {
    const ids = await connected().sendAlbum(jid, files, { quoted: quotedId ? store.messageKey(jid, quotedId) : null });
    await Promise.all(ids.map((id, i) => (files[i] ? cacheMedia(join(options.dataDir, "media"), jid, id, files[i].mimetype, files[i].body).catch(() => undefined) : undefined)));
  }

  const photos = new PhotoCache(join(options.dataDir, "photos"), store, {
    url: (jid, full) => (wa?.state.status === "conectado" ? wa.photoUrl(jid, full) : null),
  });

  /** WhatsApp apaga para todos só até ~2 dias e meio depois do envio. */
  const REVOKE_LIMIT_MS = 60 * 3_600_000;

  // ---- HTTP

  const send = async (jid: string, text: string) => {
    await connected().send(jid, text);
  };
  const markRead = async (jid: string) => {
    const wasMarked = store.clearMarkedUnread(jid);
    const keys = store.markRead(jid);
    broadcast("chat", store.getChat(jid));
    options.onRead?.(jid);
    // O recibo só dá o tique azul a quem mandou; o contador do celular zera com o "marcar como lida" da conta.
    if (!wasMarked && !keys.length) return;
    await Promise.all([
      wa?.markRead(keys).catch((e: Error) => console.warn(`Recibo de leitura falhou: ${e.message}`)),
      wa?.syncUnread(jid, false).catch((e: Error) => console.warn(`Marcar como lida no celular falhou: ${e.message}`)),
    ]);
  };

  /** "11 99999-0000" ou "+55 11 99999-0000" → só dígitos com DDI; sem DDI, assume Brasil (55). */
  const phoneDigits = (phone: string): string => {
    let digits = phone.replace(/\D/g, "").replace(/^00/, "");
    if (!phone.trim().startsWith("+") && (digits.length === 10 || digits.length === 11)) digits = `55${digits}`;
    if (digits.length < 8 || digits.length > 15) throw new Error("Número inválido. Use DDD e número, com DDI se for de fora do Brasil.");
    return digits;
  };

  /** Conversa nova ou existente: vira visível na lista e é avisada à tela. */
  const showChat = (jid: string) => {
    const chat = store.openChat(jid);
    broadcast("chat", chat);
    return chat;
  };
  const avatar = (jid: string) => photos.thumb(jid);

  // Muda a cada abertura do app; o arquivo de descoberta do MCP guarda o valor vigente.
  const token = randomBytes(32).toString("hex");
  const handler = createHandler({
    store,
    get port() {
      return port;
    },
    token,
    distDir: options.distDir,
    state: publicState,
    send: async (jid, text, opts) => {
      await connected().send(jid, text, { quoted: opts.quotedId ? store.messageKey(opts.quotedChat ?? jid, opts.quotedId) : null, mentions: opts.mentions, mentionAll: opts.mentionAll, id: opts.id });
    },
    sendMedia,
    sendAlbum,
    sendPoll: async (jid, question, options, multiple) => {
      await connected().sendPoll(jid, question, options, multiple);
    },
    businessQuickReplies: () => connected().businessQuickReplies(),
    businessLabels: () => connected().businessLabels(),
    syncLabels: (jid, add, remove) => void wa?.setChatLabels(jid, add, remove).catch((e: Error) => console.warn(`Etiquetas não sincronizadas com o celular: ${e.message}`)),
    vote: (jid, id, options) => connected().votePoll(jid, id, options),
    sendLocation: async (jid, place) => {
      await connected().sendLocation(jid, place);
    },
    sendContacts: async (jid, contacts) => {
      await connected().sendContacts(jid, contacts);
    },
    sendSticker: async (jid, from) => {
      const m = store.getMessage(from.chatJid, from.id);
      if (m?.media?.type !== "sticker") throw new Error("Figurinha não encontrada.");
      const file = await readMedia(from.chatJid, from.id);
      await sendMedia(jid, { body: file.body, mimetype: "image/webp", fileName: "figurinha.webp", sticker: true });
    },
    stickers: () => store.listStickers(),
    star: async (jid, id, starred) => ({ synced: await connected().star(jid, id, starred) }),
    pin: (jid, id, seconds) => connected().pinMessage(jid, id, seconds),
    openChat: async (target) => {
      if (target.phone) {
        const jid = await connected().checkNumber(phoneDigits(target.phone));
        if (!jid) throw new Error("Este número não tem WhatsApp. Confira o DDD e os dígitos.");
        return showChat(jid);
      }
      // Participante de grupo ou contato recebido: o número quando conhecido (o LID vira conversa também).
      return showChat(wa ? wa.conversationOf(target.jid!) : target.jid!);
    },
    checkContact: async (phone) => {
      const jid = await connected().checkNumber(phoneDigits(phone));
      return { jid, savedName: jid ? store.savedName(jid) : null };
    },
    saveContact: async ({ phone, firstName, lastName }) => {
      const contact = await saveContact(
        { resolve: (digits) => connected().checkNumber(digits), sync: (jid, full, first) => connected().syncContact(jid, full, first), store },
        { digits: phoneDigits(phone), firstName, lastName },
      );
      const chat = store.getChat(contact.jid);
      if (chat) broadcast("chat", chat);
      return contact;
    },
    deleteContact: async (jid) => {
      await connected().removeContact(jid);
      const chat = store.clearSavedName(jid);
      if (chat) broadcast("chat", chat);
    },
    setBlocked: (jid, blocked) => connected().setBlocked(jid, blocked),
    leaveGroup: async (jid) => {
      await connected().leaveGroup(jid);
      broadcast("chat", store.getChat(jid));
    },
    setGroupPhoto: async (jid, jpeg) => {
      await connected().setGroupPhoto(jid, jpeg);
      broadcast("chat", store.getChat(jid));
    },
    deleteChat: async (jid) => {
      // Celular primeiro: depois de apagar aqui, some a última mensagem que o WhatsApp exige.
      let synced = !!wa;
      if (wa) await wa.syncDeleteChat(jid).catch((e: Error) => {
        synced = false;
        console.warn(`Apagar a conversa no celular falhou: ${e.message}`);
      });
      store.deleteChat(jid);
      broadcast("reload", null);
      return { synced };
    },
    setEphemeral: (jid, seconds) => connected().setEphemeral(jid, seconds),
    syncUnread: (jid, unread) => {
      wa?.syncUnread(jid, unread).catch((e: Error) => console.warn(`Marcar como ${unread ? "não lida" : "lida"} no celular falhou: ${e.message}`));
    },
    createGroup: async (subject, participants) => showChat(await connected().createGroup(subject, participants)),
    updateParticipants: (jid, participants, action) => connected().updateParticipants(jid, participants, action),
    updateGroupInfo: async (jid, info) => {
      await connected().updateGroupInfo(jid, info);
      broadcast("chat", store.getChat(jid));
    },
    acceptInvite: async (jid, id) => showChat(await connected().acceptInvite(jid, id)),
    react: (jid, id, emoji) => connected().react(jid, id, emoji),
    editMessage: (jid, id, text) => connected().editSent(jid, id, text),
    forward: async (from, id, to) => {
      const m = store.getMessage(from, id);
      if (!m || m.deleted) throw new Error("Esta mensagem não pode ser encaminhada.");
      const text = store.messageText(from, id) ?? "";
      // Enquete e localização vão no próprio formato, não como texto "[Enquete] …".
      const extra = store.messageExtra(from, id);
      if (extra?.type === "poll") {
        await connected().sendPoll(to, extra.question, extra.options, extra.selectable !== 1);
        return;
      }
      if (extra?.type === "location") {
        await connected().sendLocation(to, { lat: extra.lat, lng: extra.lng, name: extra.name ?? undefined, address: extra.address ?? undefined });
        return;
      }
      const cards = m.contacts?.flatMap((c) => (c.phones[0] ? [{ name: c.name, phone: c.phones[0].wa ?? c.phones[0].number }] : []));
      if (cards?.length) {
        await connected().sendContacts(to, cards);
        return;
      }
      if (m.kind === "call" || m.kind === "system") throw new Error("Avisos e ligações não podem ser encaminhados.");
      // Selo "Encaminhada" no destino: o score cresce a cada encaminhamento (≥ 5 vira "muitas vezes").
      const forwardingScore = m.forwarded === 2 ? FORWARDED_MANY : m.forwarded === 1 ? 2 : 1;
      if (m.media?.type === "sticker") {
        const file = await readMedia(from, id);
        return sendMedia(to, { body: file.body, mimetype: "image/webp", fileName: "figurinha.webp", sticker: true }, undefined, forwardingScore);
      }
      if (!m.media) {
        await connected().send(to, text, { forwardingScore });
        return;
      }
      // Mídia: baixa (ou lê do cache) e envia de novo, com a mesma legenda.
      const file = await readMedia(from, id);
      let caption = text.replace(/^\[[^\]]+\]\s*/, "");
      if (m.media.fileName && caption.startsWith(m.media.fileName)) caption = caption.slice(m.media.fileName.length).trim();
      await sendMedia(to, {
        body: file.body,
        mimetype: file.mimetype,
        fileName: file.fileName ?? m.media.fileName ?? "arquivo",
        caption: caption || undefined,
        ptt: m.media.ptt,
        seconds: m.media.seconds ?? undefined,
      }, undefined, forwardingScore);
    },
    watch: async (jid) => wa?.watchPresence(jid),
    typing: async (jid, state) => {
      if (readPrefs(store).sendTyping) await wa?.typing(jid, state);
    },
    markRead,
    fetchOlder: (jid) => connected().fetchOlder(jid),
    syncArchive: (jid, archived) => {
      wa?.setArchived(jid, archived).catch((e: Error) => console.warn(`Arquivar no celular falhou: ${e.message}`));
    },
    syncMute: (jid, until) => {
      wa?.setMuted(jid, until).catch((e: Error) => console.warn(`Silenciar no celular falhou: ${e.message}`));
    },
    syncPin: (jid, pinned) => {
      wa?.setChatPinned(jid, pinned).catch((e: Error) => console.warn(`Fixar no celular falhou: ${e.message}`));
    },
    deleteMessage: async (jid, id, mode) => {
      const ref = store.messageKey(jid, id);
      if (!ref) throw new Error("Mensagem não encontrada.");
      if (mode === "everyone") {
        if (!ref.fromMe) throw new Error("Só dá para apagar para todos as mensagens que você enviou.");
        if (Date.now() - ref.at > REVOKE_LIMIT_MS) throw new Error("O WhatsApp só deixa apagar para todos até cerca de 2 dias depois do envio. Use Apagar para mim.");
        await connected().deleteForEveryone(ref);
        const message = store.markRevoked(jid, id);
        if (message) broadcast("update", { message, chat: store.getChat(jid) });
        return { synced: true };
      }
      // Para mim: tenta sincronizar com o celular; sai deste computador de qualquer forma.
      let synced = true;
      try {
        await connected().deleteForMe(ref);
      } catch {
        synced = false;
      }
      store.deleteMessage(jid, id);
      broadcast("remove", { chatJid: jid, id, chat: store.getChat(jid) });
      return { synced };
    },
    participants: (jid) => connected().participants(jid),
    profile: (jid) => connected().profile(jid),
    photo: (jid, full) => (full ? photos.full(jid) : photos.thumb(jid)),
    classify,
    saveSettings: (s) => {
      // Grava antes de avisar: sem onPrefs (modo navegador), `onPrefs?.(savePrefs(...))` nem gravava.
      if (s.prefs) {
        const saved = savePrefs(store, s.prefs);
        options.onPrefs?.(saved);
      }
      if (s.jevApiKey !== undefined) store.setSetting("jev_api_key", s.jevApiKey);
      if (s.groqApiKey !== undefined) store.setSetting("groq_api_key", s.groqApiKey);
      if (s.anthropicApiKey !== undefined) store.setSetting("anthropic_api_key", s.anthropicApiKey);
      if (s.autoTranscribe !== undefined) store.setSetting("auto_transcribe", s.autoTranscribe ? "1" : "0");
      if (s.translateLang !== undefined) store.setSetting("translate_lang", s.translateLang);
      if (s.autoTranslate !== undefined) store.setSetting("auto_translate", s.autoTranslate ? "1" : "0");
      if (s.autoSummarize !== undefined) store.setSetting("auto_summarize", s.autoSummarize ? "1" : "0");
      if (s.deepseekApiKey !== undefined) {
        store.setSetting("deepseek_api_key", s.deepseekApiKey);
        broadcast("ai", aiState());
      }
      if (s.autoClassify !== undefined) store.setSetting("auto_classify", s.autoClassify ? "1" : "0");
      if (s.classifyProvider !== undefined) store.setSetting("classify_provider", s.classifyProvider);
      broadcast("state", publicState());
    },
    logout: () => connected().logout(),
    reconnect: () => wa?.wake("Reconectando a pedido."),
    reset: async (reconnect) => {
      for (const timer of pending.values()) clearTimeout(timer);
      pending.clear();
      store.clearConversations();
      broadcast("reload", null);
      // Desconectar e ler o QR de novo traz o histórico do número outra vez.
      if (reconnect) await connected().logout();
    },
    mcp: {
      status: async () => {
        const bin = findClaudeBin();
        const entry = options.mcpEntry;
        let registered = false;
        if (bin) {
          // `claude mcp get` sai com erro quando o servidor não existe: runClaude rejeita → não registrado.
          registered = await mcpRegistered(bin);
        }
        return { claudeFound: !!bin, registered, command: entry ? displayCommand(entry, bin ?? "claude") : null, file: options.mcpFile ?? join(options.dataDir, "mcp.json") };
      },
      register: registerMcp,
      unregister: async () => {
        const bin = findClaudeBin();
        if (!bin) throw new Error("Claude Code não encontrado neste PC.");
        await runClaude(bin, removeArgs(), "", options.dataDir, 30_000).catch(rethrowPlain);
      },
    },
    agent: {
      list: () => [...agentJobs.values()],
      start: startAgent,
      dismiss: (jid) => {
        if (agentJobs.get(jid)?.status === "rodando") throw new Error("Espere o Claude terminar.");
        agentJobs.delete(jid);
        broadcast("agent", { jid, job: null });
      },
    },
    ai: {
      status: aiState,
      draft: async (jid, own = "") => {
        const { chat, messages } = await chatOrThrow(jid);
        const p = provider();
        const { text } = await tracked(p, "rascunho", jid, () =>
          p === "claude"
            ? claude.draft(chat.name, messages, aiInstructions(), own)
            : deepseek.draft(requireDeepseekKey(), chat.name, messages, aiInstructions(), own),
        );
        return text;
      },
      summarize: async (jid) => {
        const target = summaryTarget();
        const { chat, messages } = await chatOrThrow(jid, target.provider);
        const { summary } = await tracked(
          target.provider,
          "resumo",
          jid,
          () => (target.provider === "claude" ? summaryClaude.summarize(chat.name, messages) : summaryDeepseek.summarize(requireDeepseekKey(), chat.name, messages)),
          target.model,
        );
        return summary;
      },
      persona: async (jid, force) => {
        const dir = join(options.dataDir, "personas");
        const cached = await cachedAudioSummary<PersonaRecord>(dir, jid, "persona");
        if (!force) return cached;
        if (!readPrefs(store).usePersona) throw new Error("O perfil por IA está desligado em Configurações › Geral › Funções.");
        const chat = store.getChat(jid);
        if (!chat) throw new Error("Conversa não encontrada.");
        const messages = (await withTranscripts(jid, store.listMessages(jid, null, PERSONA_WINDOW.messages))).filter((m) => m.text.trim());
        if (messages.filter((m) => !m.fromMe).length < 3) throw new Error("Ainda há poucas mensagens desta pessoa para montar um perfil.");
        const target = summaryTarget();
        const { persona } = await tracked(
          target.provider,
          "resumo",
          jid,
          () => (target.provider === "claude" ? summaryClaude.persona(chat.name, messages) : summaryDeepseek.persona(requireDeepseekKey(), chat.name, messages)),
          target.model,
        );
        const record: PersonaRecord = { ...persona, at: Date.now(), messages: messages.length };
        await saveAudioSummary(dir, jid, "persona", record);
        return record;
      },
      usage: (days, provider = null) => store.aiUsageSummary(days === null ? null : Date.now() - days * 86_400_000, usdBrl(), provider),
      setUsdBrl: (rate) => store.setSetting("usd_brl", rate === null ? null : String(rate)),
      setProvider: (p) => {
        store.setSetting("ai_provider", p);
        broadcast("ai", aiState());
      },
      setDeepseekModel: (model) => {
        store.setSetting("deepseek_model", model);
        broadcast("ai", aiState());
      },
      setClaudeModel: (model) => {
        store.setSetting("claude_model", model);
        broadcast("ai", aiState());
      },
      setSummaryModel: (choice) => {
        const current = summaryChoice();
        store.setSetting("summary_ai", JSON.stringify({ ...current, ...choice }));
        broadcast("ai", aiState());
      },
      setDeepseekOptions: (options) => {
        store.setSetting("deepseek_options", options ? JSON.stringify(options) : null);
        broadcast("ai", aiState());
      },
      setClaudeOptions: (options) => {
        store.setSetting("claude_options", options ? JSON.stringify(options) : null);
        broadcast("ai", aiState());
      },
      setJevContext: (n) => {
        store.setSetting("jev_context", n === null ? null : String(n));
        broadcast("ai", aiState());
      },
      setInstructions: (text) => {
        store.setSetting("ai_instructions", text?.trim() ? text.trim() : null);
        broadcast("ai", aiState());
      },
    },
    media: (jid, id) => readMedia(jid, id, true),
    transcribe,
    cachedTranslation: async (jid, id) => {
      const cached = await cachedTranslation(translationsDir(), jid, id);
      return cached?.text && cached.to === translateLang() ? { from: cached.from, text: cached.text } : null;
    },
    chatLanguage,
    translate: async (jid, text) => {
      const { lang } = chatLanguage(jid);
      // Contato no idioma padrão: nada a traduzir.
      if (lang === translateLang()) return { to: lang, text };
      const parsed = parseTranslation(await runTranslate(jid, translateOutgoingPrompt(text, lang)));
      return { to: lang, text: parsed.text || text };
    },
    transcribeRecording: (body, mimetype) => {
      const key = groqKey();
      if (!key) return Promise.reject(new Error("Configure a chave da Groq em Configurações › IA para transcrever."));
      return transcribeAudio(fetch, key, body, mimetype);
    },
    cachedTranscript: async (jid, id) => {
      const dir = join(options.dataDir, "transcripts");
      const [text, summary] = await Promise.all([cachedTranscript(dir, jid, id), cachedAudioSummary(dir, jid, id)]);
      return { text, summary };
    },
    summarizeAudio,
    proposeVoucher: async (jid, caption, voucher) => {
      // Template copiado pelo build para dist/voucher (pasta voucher/ do projeto).
      const { body, fileName } = await renderVoucherPdf(join(options.distDir, "voucher"), voucher);
      const chat = store.setPendingDraft(jid, { text: caption, media: { body, mimetype: "application/pdf", fileName }, source: "claude" });
      broadcast("chat", chat);
      return chat;
    },
    sendLog: () => ({ file: deliveryLog.file, lines: deliveryLog.tail(200) }),
    vigilanciaStatus,
    vigilanciaSalvar,
    vigilanciaCiclo,
    exportChat: async (jid, withMedia) => {
      const chat = store.getChat(jid);
      if (!chat) throw new Error("Conversa não encontrada.");
      const rows = store.exportRows(jid);
      const fileName = exportFileName(chat.name, withMedia);
      const file = join(tmpdir(), `whatsapp-inbox-export-${process.pid}-${Date.now()}.${withMedia ? "zip" : "txt"}`);
      if (!withMedia) {
        await writeFile(file, renderExport(rows, { chatName: chat.name, withMedia: false }).text, "utf8");
        return { file, fileName, mimetype: "text/plain; charset=utf-8" };
      }
      // Mídia do cache (ou baixada do WhatsApp); a que expirou fica marcada no texto em vez de derrubar o export.
      const loaded = new Map<string, Buffer>();
      for (const r of rows) {
        if (!r.media || r.deleted) continue;
        const m = await readMedia(jid, r.id).catch(() => null);
        if (m) loaded.set(r.id, m.body);
      }
      const { text, attachments } = renderExport(rows, { chatName: chat.name, withMedia: true, available: (id) => loaded.has(id) });
      const entries = [{ name: fileName.replace(/\.zip$/, ".txt"), data: Buffer.from(text, "utf8") }, ...attachments.map((a) => ({ name: a.name, data: loaded.get(a.id)! }))];
      await writeFile(file, zipSync(entries));
      return { file, fileName, mimetype: "application/zip" };
    },
    backup: async () => {
      const file = join(tmpdir(), `whatsapp-inbox-backup-${process.pid}-${Date.now()}.db`);
      store.db.prepare("vacuum into ?").run(file);
      return file;
    },
    subscribe: (res) => {
      res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store", connection: "keep-alive" });
      res.write(`event: state\ndata: ${JSON.stringify(publicState())}\n\n`);
      clients.add(res);
      res.on("close", () => clients.delete(res));
    },
    onChatChanged: (jid) => {
      if (jid === "*") broadcast("reload", null);
      else broadcast("chat", store.getChat(jid));
    },
  });

  const server = createServer(handler);
  await new Promise<void>((resolveListen, reject) => {
    server.once("error", reject);
    server.listen(options.port, "127.0.0.1", () => {
      server.off("error", reject);
      resolveListen();
    });
  });
  port = (server.address() as AddressInfo).port;

  if (!disabled) startWhatsApp().catch((e) => process.stderr.write(`[whatsapp] ${e instanceof Error ? e.message : e}\n`));
  if (jevKey() && classifier() === "jev") void getJev();

  options.onPrefs?.(readPrefs(store));
  fireReminders();

  return {
    port,
    token,
    prefs: () => readPrefs(store),
    send,
    markRead,
    avatar,
    connection: () => (wa?.state ?? bootingState),
    wake: () => wa?.wake(),
    logout: () => connected().logout(),
    exportSettings: () => ({
      settings: store.listSettings().filter(([key]) => !PER_NUMBER_SETTINGS.has(key) && !key.startsWith("poll_lid")),
      labels: store.listLabels(),
      quickReplies: store.listQuickReplies(),
    }),
    importSettings: (snapshot) => {
      for (const [key, value] of snapshot.settings) if (!PER_NUMBER_SETTINGS.has(key) && !key.startsWith("poll_lid")) store.setSetting(key, value);
      store.saveLabels(snapshot.labels);
      store.saveQuickReplies(snapshot.quickReplies);
      options.onPrefs?.(readPrefs(store));
      broadcast("state", publicState());
    },
    close: async () => {
      clearInterval(heartbeat);
      clearInterval(reminderTimer);
      for (const timer of pending.values()) clearTimeout(timer);
      await vigilancia?.parar();
      await wa?.stop();
      for (const res of clients) res.end();
      // A janela mantém o SSE aberto: sem derrubar as conexões, close() nunca termina
      // (era o que travava a instalação de atualizações).
      const closed = new Promise<void>((r) => server.close(() => r()));
      server.closeAllConnections();
      await closed;
      store.db.close();
    },
  };
}
