import type { Chat, ChatHead, Message } from "./db.ts";

/** O que o app faz com uma mensagem recebida; cada ação liga no seu serviço (IA, Groq, notificação do Windows). */
export type IncomingActions = {
  /** Pede a classificação da conversa (o app espera a rajada da pessoa terminar e classifica uma por vez). */
  classify(jid: string): void;
  /** Baixa o áudio e, com `ai`, transcreve se a conversa pedir. Resolve quando termina. */
  audio(chat: Chat, message: Message, ai: boolean): Promise<unknown>;
  /** Tradução automática de mensagem de texto (o app decide se a conversa pede). Opcional. */
  text?(chat: Chat, message: Message, ai: boolean): Promise<unknown>;
  /** Mensagem ao vivo (fora da fila offline): notificação, se a conversa não estiver arquivada nem silenciada. */
  notify(chat: Chat, message: Message): void;
  /** A fila offline (o que chegou com o app fechado) ainda está chegando. */
  syncing(): boolean;
};

export type IncomingEvent = { message: Message; chat: Chat; live: boolean; offline?: boolean; before?: ChatHead | null };

/**
 * IA da fila offline só na conversa que estava Aberta antes de a fila chegar (decisão do Renan, 01/12/2026):
 * Aguardando, Resolvida ou arquivada fica sem classificar nem transcrever até alguém abrir (economiza tokens e
 * tempo na abertura). A mensagem nova reabre a conversa, por isso vale o estado de antes (`before`); conversa
 * que não existia nasce Aberta e conta como tal.
 */
export const offlineAiAllowed = (before: ChatHead | null | undefined): boolean => !before || (before.status === "aberta" && !before.archived);

/**
 * Ao vivo: classifica, baixa e transcreve na hora e notifica, como sempre. Fila offline: guarda por conversa
 * e, só depois do fim da fila, pede a classificação das conversas abertas e baixa os áudios um por vez
 * (transcrevendo os das abertas), sem disputar o servidor com a rajada.
 */
export function incomingRouter(actions: IncomingActions) {
  type Deferred = { chat: Chat; ai: boolean; classify: boolean; audios: Message[]; texts: Message[] };
  const deferred = new Map<string, Deferred>();
  let audios: Promise<unknown> = Promise.resolve();
  let texts: Promise<unknown> = Promise.resolve();
  let timer: ReturnType<typeof setTimeout> | null = null;

  /** Fim da fila: solta o que esperava. Devolve a promessa dos áudios (para quem quiser esperar, como os testes). */
  function flush(): Promise<unknown> {
    if (timer) clearTimeout(timer);
    timer = null;
    if (actions.syncing() || !deferred.size) return audios;
    const jobs = [...deferred.values()];
    deferred.clear();
    for (const d of jobs) if (d.ai && d.classify) actions.classify(d.chat.jid);
    for (const d of jobs) for (const m of d.audios) audios = audios.then(() => actions.audio(d.chat, m, d.ai)).catch(() => undefined);
    // Tradução só nas conversas que a IA da fila pode tocar, uma por vez e sem atrasar os áudios.
    for (const d of jobs) if (d.ai) for (const m of d.texts) texts = texts.then(() => actions.text?.(d.chat, m, d.ai)).catch(() => undefined);
    return audios;
  }

  return {
    message(event: IncomingEvent): void {
      const { message, chat, live, offline } = event;
      if (!live || message.fromMe) return;
      // Ligação e avisos não mudam o assunto da conversa: não pedem classificação.
      const asks = message.kind !== "call" && message.kind !== "system";
      const audio = message.media?.type === "audio";
      const plain = message.kind === "text" && !message.media && !!message.text?.trim();
      if (offline) {
        let d = deferred.get(chat.jid);
        // A 1ª mensagem da conversa na fila diz como ela estava antes; as seguintes já a veem reaberta.
        if (!d) deferred.set(chat.jid, (d = { chat, ai: offlineAiAllowed(event.before), classify: false, audios: [], texts: [] }));
        d.chat = chat;
        d.classify ||= asks;
        if (audio) d.audios.push(message);
        if (plain) d.texts.push(message);
        // Chegou atrasada, depois do fim da fila: solta no próximo giro (junta as do mesmo lote).
        if (!actions.syncing()) timer ??= setTimeout(flush, 0);
        return;
      }
      if (asks) actions.classify(chat.jid);
      if (audio) actions.audio(chat, message, true).catch(() => undefined);
      // Uma tradução por vez (mesma cadeia da fila offline); não bloqueia o recebimento nem a classificação.
      if (plain && actions.text) texts = texts.then(() => actions.text?.(chat, message, true)).catch(() => undefined);
      actions.notify(chat, message);
    },
    /** Estado da conexão: a fila terminou (ou a conexão caiu), solta o que esperava. */
    connection(state: { syncing?: boolean }): void {
      if (!state.syncing) void flush();
    },
    flush,
  };
}
