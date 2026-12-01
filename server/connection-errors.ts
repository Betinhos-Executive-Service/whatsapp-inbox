/**
 * Erros técnicos do Baileys ("Connection Closed", "Stream Errored (ack)"...) traduzidos para quem usa o app.
 * O texto original continua no envios.log e no conexao.log.
 */

export const OFFLINE_TIMEOUT = "O WhatsApp ficou sem conexão por mais de 1 minuto e a mensagem não saiu. Confira a internet e clique em Reconectar agora.";
export const VERSION_REJECTED = "O WhatsApp está recusando a versão do app (erro 405). O app segue tentando com a versão mais nova; se não voltar, atualize o app.";

const DROPPED = /Connection Closed|Connection Terminated|Connection was lost|Stream Errored|caiu antes da confirmação|socket hang up|ECONNRESET/i;
const NO_INTERNET = /ENOTFOUND|EAI_AGAIN|ENETUNREACH|ETIMEDOUT|getaddrinfo/i;

/** Falha de envio: diz o que houve e o que fazer. */
export function sendErrorText(message: string): string {
  if (DROPPED.test(message)) return "A conexão com o WhatsApp caiu durante o envio e a mensagem não saiu. Clique em Reenviar.";
  if (NO_INTERNET.test(message)) return "Sem internet: a mensagem não saiu. Confira a conexão e clique em Reenviar.";
  if (/^Timed Out$/i.test(message)) return "O WhatsApp demorou demais para responder e a mensagem não saiu. Clique em Reenviar.";
  return message;
}

/** Motivo da queda da conexão, pelo código do Baileys. */
export function connectionErrorText(code: number | undefined, message: string | undefined): string | null {
  if (code === 405) return VERSION_REJECTED;
  if (code === 440) return "Este WhatsApp foi aberto em outro computador e a conexão daqui caiu. Feche o outro e clique em Reconectar agora.";
  if (message && NO_INTERNET.test(message)) return "Sem internet: não foi possível falar com o WhatsApp. O app tenta de novo sozinho.";
  if (code === 408 || code === 428 || code === 500 || code === 503 || code === 515 || (message && DROPPED.test(message))) {
    return "A conexão com o WhatsApp caiu. O app está reconectando sozinho.";
  }
  return message ?? null;
}

/** Nó que o servidor mandou junto com o erro de stream (ex.: `[ack id=... class=...]`), para o conexao.log. */
export function streamErrorDetail(error: unknown): string | null {
  const data = (error as { data?: { tag?: unknown; attrs?: Record<string, unknown> } | null } | undefined)?.data;
  if (!data || typeof data.tag !== "string") return null;
  const attrs = Object.entries(data.attrs ?? {})
    .map(([k, v]) => `${k}=${String(v)}`)
    .join(" ");
  return `[${data.tag}${attrs ? ` ${attrs}` : ""}]`;
}
