// Paridade das ESCRITAS do Store: aplica as mesmas operações no Store do Node (server/db.ts) e no do Rust
// (rust/inbox-core/examples/ops.rs), em dois bancos iguais, e compara o retorno de cada operação e o conteúdo de todas as tabelas.
//
// Uso (Node 26, que roda .ts direto):
//   export PATH=$HOME/.nvm/versions/node/v26.12.1/bin:$PATH
//   (cd rust && cargo build --release -p inbox-core --example ops)
//   node bench/parity-store.mjs                    # suíte sintética sobre banco vazio
//   node bench/parity-store.mjs --real <inbox.db>  # operações geradas a partir de uma CÓPIA de banco real
// Opções: --dir <pasta temporária>, --keep (não apaga os bancos), --verbose (mostra todas as diferenças).
// O banco informado em --real nunca é alterado: o script trabalha em cópias.
import { DatabaseSync } from "node:sqlite";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve as resolvePath } from "node:path";
import { Store } from "../server/db.ts";

const argv = process.argv.slice(2);
const flag = (n) => argv.includes(n);
const opt = (n) => (argv.includes(n) ? argv[argv.indexOf(n) + 1] : null);
const realDb = opt("--real");
const verbose = flag("--verbose");
const root = resolvePath(import.meta.dirname, "..");
const bin = ["release", "debug"].map((p) => join(root, "rust/target", p, "examples/ops")).find(existsSync);
if (!bin) throw new Error("compile antes: (cd rust && cargo build --release -p inbox-core --example ops)");
const dir = mkdtempSync(join(opt("--dir") ?? tmpdir(), "parity-store-"));

// ---------------------------------------------------------------- construção das operações

const T0 = Date.now();
let clock = T0;
const ops = [];
/** Registra uma operação e devolve o índice dela (para `ref`). `now` fixa o relógio da operação nos dois lados. */
const op = (method, args = [], now) => {
  clock += 1000;
  ops.push({ method, args, now: now ?? clock });
  return ops.length - 1;
};
let checkpoint = null; // índice a partir do qual vem a parte destrutiva (apagar/trocar conta); as tabelas são comparadas antes dela
const mark = () => { checkpoint = ops.length; };
const ref = (i, key = null) => ({ $ref: [i, key] });

let seq = 0;
const WAITING = "Aguardando esta mensagem. Se demorar, veja no celular.";
const msg = (chatJid, id, o = {}) => ({ chatJid, id, fromMe: false, at: T0 - 86_400_000 + ++seq * 1000, text: `texto ${id}`, kind: "text", rawJid: chatJid, ...o });
const media = (o) => JSON.stringify({ mediaKey: "a2V5", directPath: "/v/x", url: "https://m/x", mimetype: "application/octet-stream", fileName: null, size: 10, ...o });

function buildSynthetic() {
  const A = "5511999990001@s.whatsapp.net", B = "5511999990002@s.whatsapp.net", C = "5511999990003@s.whatsapp.net";
  const D = "5511999990004@s.whatsapp.net", E = "5511999990008@s.whatsapp.net", Y = "5511999990007@s.whatsapp.net";
  const Z = "5511000000000@s.whatsapp.net"; // nunca criada
  const G = "120363000000000001@g.us", P1 = "5511999990009@s.whatsapp.net", P2 = "5511999990010@s.whatsapp.net";
  const L = "900100200300@lid", PN = "5511999990005@s.whatsapp.net";
  const L2 = "900100200301@lid", PN2 = "5511999990006@s.whatsapp.net", PN3 = "5511999990011@s.whatsapp.net";

  // --- configuração e conversas
  op("setSetting", ["foo", "bar"]); op("getSetting", ["foo"]); op("listSettings"); op("setSetting", ["foo", null]); op("getSetting", ["foo"]);
  op("ensureChat", [A, {}]); op("ensureChat", [B, { status: "resolvida", unread: 2 }]); op("ensureChat", [A, { status: "resolvida" }]);
  op("ensureChat", [D, {}]); op("ensureChat", [E, {}]); op("chatHead", [A]); op("chatHead", [Z]); op("hasChat", [Z]);
  op("setNames", [Y, { saved: "Pessoa Y" }]); op("ensureChat", [Y, {}]); op("getChat", [Y]);
  op("setNames", [A, { saved: "Cliente A", push: "A Push" }]); op("setNames", [A, { saved: "Cliente A", push: "A Push" }]);
  op("setNames", [A, {}]); op("setNames", [A, { saved: "", push: "" }]); op("setNames", [A, { push: "Novo Push" }]); op("setNames", [B, { push: "Bê" }]);
  op("setNames", [P1, { push: "João Push" }]); op("setNames", [Z, { saved: "Fantasma" }]);
  op("savedName", [A]); op("savedName", [Z]); op("savedName", [B]); op("contactName", [A]); op("contactName", [B]); op("contactName", [Z]); op("listContacts");

  // --- mensagens em A
  op("addMessage", [msg(A, "A0", { at: T0 - 90 * 86_400_000, text: "antiga" }), false]);
  op("addMessage", [msg(A, "A1", { text: "Olá, preciso de cotação" }), true]);
  op("addMessage", [msg(A, "A1", { text: "duplicada" }), true]);
  op("addMessage", [msg(A, "A2", { text: "Resposta minha", fromMe: true, ack: 1 }), true]);
  op("addMessage", [msg(A, "A3", { text: "Pode ser amanhã?", quoted: JSON.stringify({ id: "A1", text: "Olá", fromMe: false }) }), true]);
  op("insertMessage", [msg(A, "A4", { text: "segunda mensagem" }), true]);
  op("insertMessage", [msg(A, "A4", { text: "repetida" }), true]);
  op("addMessage", [msg(A, "A5", { text: "silenciosa", silent: true }), true]);
  op("addMessage", [msg(A, "A6", { text: "enviada com raw", fromMe: true, raw: [1, 2, 3, 250, 0, 255], ack: 2 }), true]);
  op("addMessage", [msg(A, "A7", { text: "encaminhada", forwarded: 2, participant: null, contacts: JSON.stringify([{ name: "X", phone: "1" }]) }), true]);
  op("addMessage", [msg(A, "A8", { text: "ack ignorado em recebida", ack: 3 }), true]);
  op("addMessage", [msg(A, "A9", { text: "histórico enviado por mim", fromMe: true, ack: 4 }), false]);
  op("getMessage", [A, "A6"]); op("getMessage", [A, "A7"]); op("rawMessage", ["A6"]); op("rawMessage", ["A1"]); op("rawMessage", ["nope"]);
  op("setSentAt", [A, "A2", T0 - 1000]); op("setSentAt", [A, "A2", T0 - 1000]); op("setSentAt", [A, "A1", T0]); op("setSentAt", [A, "nope", T0]);
  op("setAck", [A, "A2", 3]); op("setAck", [A, "A2", 2]); op("setAck", [A, "A1", 3]); op("setAck", [A, "nope", 3]); op("setAck", [A, "A6", 5]);

  // --- mensagens que não decifraram
  op("addMessage", [msg(A, "W1", { kind: "system", text: WAITING }), true]);
  op("fillWaiting", [msg(A, "W1", { text: "Conteúdo real do reenvio", at: T0 - 50_000 })]);
  op("fillWaiting", [msg(A, "W1", { text: "de novo" })]); op("fillWaiting", [msg(A, "A1", { text: "não é aviso" })]);
  op("addMessage", [msg(A, "W2", { kind: "system", text: WAITING }), true]);
  op("dropWaiting", [A, "W2"]); op("dropWaiting", [A, "W2"]); op("dropWaiting", [A, "A1"]);
  op("addMessage", [msg(B, "W3", { kind: "system", text: WAITING }), false]);
  op("dropWaiting", [B, "W3"]);

  // --- leitura
  op("addMessage", [msg(A, "W4", { kind: "system", text: WAITING }), true]);
  op("addMessage", [msg(A, "A10", { text: "mais uma recebida" }), true]);
  op("getChat", [A]); op("markRead", [A]); op("markRead", [A]); op("markRead", [Z]); op("dropWaiting", [A, "W4"]);
  op("ensureChat", [C, { unread: 3 }]);
  for (let i = 1; i <= 4; i++) op("addMessage", [msg(C, `C${i}`, { text: `histórico ${i}` }), false]);
  op("getChat", [C]); op("markRead", [C]);
  // lida em outro aparelho
  op("addMessage", [msg(A, "R1", { at: T0 - 40_000 }), true]); op("addMessage", [msg(A, "R2", { at: T0 - 30_000 }), true]); op("addMessage", [msg(A, "R3", { at: T0 - 20_000 }), true]);
  op("markReadElsewhere", [A, ["R2", "nope"], null]); op("getChat", [A]);
  op("markReadElsewhere", [A, ["nope"], T0 - 10_000]); op("markReadElsewhere", [A, [], 0]);
  op("addMessage", [msg(A, "R4"), true]); op("updateChat", [A, { markedUnread: true }]);
  op("markReadElsewhere", [A, [], 0]); op("markReadElsewhere", [A, [], 0]);
  op("addMessage", [msg(A, "R5"), true]); op("markReadElsewhere", [A, [], null]);
  op("markReadElsewhere", [Z, ["x"], null]);
  op("addMessage", [msg(A, "R6"), true]); op("markReadElsewhere", [A, ["R6"], null]);
  op("updateChat", [A, { markedUnread: true }]); op("clearMarkedUnread", [A]); op("clearMarkedUnread", [A]); op("clearMarkedUnread", [Z]);

  // --- atualizações de conversa
  op("updateChat", [A, { status: "resolvida" }]); op("updateChat", [A, { status: "aberta" }]);
  op("updateChat", [A, { pinned: true }]); op("updateChat", [A, { pinned: false }]);
  op("updateChat", [A, { archived: true }]); op("updateChat", [A, { archived: false }]);
  op("updateChat", [A, { mutedUntil: T0 + 1_000_000 }]); op("updateChat", [A, { mutedUntil: null }]);
  op("updateChat", [A, { autoTranscribe: "on" }]); op("updateChat", [A, { autoTranscribe: null }]);
  op("updateChat", [A, { extraLabels: ["Reserva", "Reserva", "Inexistente", "Financeiro"] }]); op("updateChat", [A, { extraLabels: [] }]);
  op("updateChat", [A, { label: "Cotação" }]); op("labelExamples", [B, 10]); op("updateChat", [A, { label: null }]); op("updateChat", [A, { label: "" }]);
  op("updateChat", [A, { label: "Operação", status: "aguardando", pinned: true, archived: true }]);
  op("updateChat", [D, { label: "Reserva" }]); // sem mensagens: nenhum exemplo
  op("updateChat", [Z, { status: "resolvida", pinned: true }]); op("updateChat", [Z, { extraLabels: ["Reserva"] }]);
  op("updateChat", [A, {}]);
  op("openChat", [Z]); op("openChat", [A]); op("openChat", ["5511999990020@s.whatsapp.net"]);
  op("setEphemeral", [A, 604800]); op("setEphemeral", [A, 604800]); op("setEphemeral", [A, 0]); op("setEphemeral", [A, null]); op("setEphemeral", ["nada@s.whatsapp.net", 86400]);
  op("setNote", [A, "Cliente VIP"]); op("setNote", [A, "   "]); op("setNote", [A, "  com espaços  "]); op("setNote", [A, null]); op("setNote", [Z, "x"]);

  // --- IA
  op("saveClassification", [A, { label: "Cotação", confidence: 0.91, needsReply: 1, urgent: 0, priority: "media", reason: "pede preço" }]);
  op("raisePriority", [A, "cliente irritado"]); op("raisePriority", [A, "de novo"]); op("raisePriority", [B, "sem classificação"]); op("raisePriority", [Z, "x"]);
  op("saveClassificationError", [A, "falhou"]); op("saveClassificationError", [Z, "x"]);
  op("updateChat", [A, { label: "Reserva" }]); // manual
  op("saveClassification", [A, { label: "Financeiro", confidence: 0.5, needsReply: 0, urgent: 1 }]); // não troca a manual
  op("saveClassification", [B, { label: "Pessoal", confidence: 1, needsReply: 0.5, urgent: 0.25, reason: null }]);
  op("saveClassification", [Z, { label: "Outros", confidence: 1, needsReply: 0, urgent: 0 }]);

  // --- grupo, autor e exportação
  op("ensureChat", [G, {}]);
  op("addMessage", [msg(G, "G1", { participant: P1, text: "João: oi pessoal" }), true]);
  op("addMessage", [msg(G, "G2", { participant: P1, text: "sem prefixo aqui" }), true]);
  op("addMessage", [msg(G, "G3", { participant: P1, text: `${"x".repeat(61)}: longo` }), true]);
  op("addMessage", [msg(G, "G4", { participant: P1, text: `${"😀".repeat(30)}: trinta emojis` }), true]);
  op("addMessage", [msg(G, "G5", { participant: P1, text: `${"😀".repeat(31)}: trinta e um` }), true]);
  op("addMessage", [msg(G, "G6", { fromMe: true, text: "Eu: parece autor", participant: null }), true]);
  op("addMessage", [msg(G, "G7", { participant: P2, text: ": começa com dois-pontos" }), true]);
  op("addMessage", [msg(G, "G8", { participant: "", text: "Ana: participante vazio" }), true]);
  op("addMessage", [msg(G, "G9", { participant: P2, text: "Maria: com mídia", kind: "image", media: media({ type: "image", mimetype: "image/jpeg", fileName: "foto.jpg" }) }), true]);
  op("addMessage", [msg(G, "G10", { participant: P2, text: "doc", kind: "document", media: "{inválido" }), true]);
  op("addMessage", [msg(G, "G11", { participant: P2, text: "nulo", kind: "document", media: "null" }), true]);
  op("addMessage", [msg(G, "G12", { participant: P2, text: "sem mimetype", kind: "audio", media: JSON.stringify({ type: "audio" }) }), true]);
  op("markRevoked", [G, "G2"]);
  op("exportRows", [G]); op("exportRows", [A]); op("exportRows", [Z]);
  for (const id of ["G1", "G2", "G3", "G4", "G5", "G6", "G7", "G8", "nope"]) op("messageText", [G, id]);
  op("editMessage", [G, "G1", "novo texto"]); op("editMessage", [G, "G1", "novo texto"]); op("editMessage", [G, "G3", "curto"]); op("editMessage", [G, "G4", "t"]);
  op("editMessage", [G, "G6", "editada minha"]); op("editMessage", [G, "nope", "x"]); op("editMessage", [Z, "x", "y"]);

  // --- mídias, figurinhas e links
  const t = () => T0 - 5_000_000 + ++seq * 100;
  op("addMessage", [msg(A, "IMG1", { at: t(), kind: "image", text: "foto do carro", media: media({ type: "image", mimetype: "image/jpeg", size: 1000 }) }), true]);
  op("addMessage", [msg(A, "VID1", { at: t(), kind: "video", text: "video_100%", fromMe: true, media: media({ type: "video", mimetype: "video/mp4", size: 2000 }) }), true]);
  op("addMessage", [msg(A, "DOC1", { at: t(), kind: "document", text: "", media: media({ type: "document", fileName: "Contrato_final.pdf" }) }), true]);
  op("addMessage", [msg(A, "DOC2", { at: t(), kind: "document", text: "planilha", media: media({ type: "document", fileName: "100%_ok.xlsx" }) }), true]);
  op("addMessage", [msg(A, "DOC3", { at: t(), kind: "document", text: "barra", media: media({ type: "document", fileName: "a\\b.txt" }) }), true]);
  op("addMessage", [msg(A, "DOC4", { at: t(), kind: "document", text: "sem nome", media: media({ type: "document" }) }), true]);
  op("addMessage", [msg(A, "LNK1", { at: t(), text: "veja https://exemplo.com/x" }), true]);
  op("addMessage", [msg(A, "LNK2", { at: t(), text: "www.site.com.br", fromMe: true }), true]);
  op("addMessage", [msg(A, "LNK3", { at: t(), text: "http://a.b _sublinhado_" }), true]);
  op("addMessage", [msg(A, "AUD1", { at: t(), kind: "audio", text: "🎤", media: media({ type: "audio", mimetype: "audio/ogg", ptt: true }) }), true]);
  op("addMessage", [msg(A, "ST1", { at: t(), kind: "sticker", text: "figurinha", media: media({ type: "sticker", size: 500 }) }), true]);
  op("addMessage", [msg(A, "ST2", { at: t(), kind: "sticker", text: "figurinha", media: media({ type: "sticker", size: 500 }) }), true]);
  op("addMessage", [msg(B, "ST3", { at: t(), kind: "sticker", text: "figurinha", media: media({ type: "sticker", size: 0 }) }), true]);
  op("addMessage", [msg(B, "ST4", { at: t(), kind: "sticker", text: "figurinha", media: "{quebrado" }), true]);
  op("addMessage", [msg(B, "ST5", { at: t(), kind: "sticker", text: "figurinha", media: "null" }), true]);
  op("addMessage", [msg(B, "ST6", { at: t(), kind: "sticker", text: "figurinha", media: JSON.stringify({ type: "sticker", size: "abc" }) }), true]);
  op("listStickers", [40]); op("listStickers", [1]); op("listStickers", [2]);
  op("markRevoked", [A, "LNK3"]);
  for (const g of ["visual", "docs", "links"]) op("listMedia", [A, g, null, {}, 60]);
  op("listMedia", [A, "visual", T0 - 5_000_000 + 500, {}, 1]);
  op("listMedia", [A, "docs", null, { q: "100%" }, 60]); op("listMedia", [A, "docs", null, { q: "_" }, 60]); op("listMedia", [A, "docs", null, { q: "\\" }, 60]);
  op("listMedia", [A, "docs", null, { q: " contrato " }, 60]); op("listMedia", [A, "docs", null, { q: "   " }, 60]);
  op("listMedia", [A, "visual", null, { q: "carro" }, 60]); op("listMedia", [A, "visual", null, { from: "me" }, 60]); op("listMedia", [A, "visual", null, { from: "them" }, 60]);
  op("listMedia", [A, "links", null, { q: "exemplo" }, 60]); op("listMedia", [A, "links", null, { from: "me" }, 60]); op("listMedia", [Z, "visual", null, {}, 60]);
  op("getMediaRef", [A, "IMG1"]); op("updateMediaPath", [A, "IMG1", "/v/novo", "https://m/novo"]); op("getMediaRef", [A, "IMG1"]);
  op("updateMediaPath", [A, "A1", "/v/n", "u"]); op("updateMediaPath", [A, "nope", "/v/n", "u"]); op("getMediaRef", [A, "A1"]); op("getMediaRef", [A, "nope"]);
  op("updateMediaPath", [B, "ST5", "/v/n", "u"]); op("getMediaRef", [B, "ST5"]); op("updateMediaPath", [B, "ST4", "/v/n", "u"]);
  op("updateMediaPath", [A, "DOC4", "/novo", "https://novo"]); op("getMediaRef", [A, "DOC4"]);

  // --- enquetes, votos e extras
  const poll = { type: "poll", question: "Qual horário?", options: ["8h", "9h", "10h"], selectable: 1, secret: "c2VjcmV0" };
  op("addMessage", [msg(A, "P1", { kind: "poll", text: "📊 Qual horário?", extra: JSON.stringify(poll) }), true]);
  op("addMessage", [msg(A, "X1", { text: "extra quebrado", extra: "{quebrado" }), true]);
  op("recordVote", [A, "P1", "me", ["8h"]]); op("recordVote", [A, "P1", A, ["9h", "10h"]]);
  op("recordVote", [A, "P1", A, ["10h"]], clock - 600_000); // voto mais velho que o gravado: ignorado
  op("recordVote", [A, "P1", P1, ["8h", "fora-da-lista"]]); op("recordVote", [A, "P1", P1, []]); op("recordVote", [A, "P1", "me", ["8h"]]);
  op("recordVote", [A, "PX", "me", ["a"]]); op("recordVote", [Z, "P1", "me", ["a"]]);
  op("pollRef", [A, "P1"]); op("pollRef", [A, "A1"]); op("pollRef", [A, "nope"]); op("pollRef", [A, "X1"]);
  op("pollChat", ["P1"]); op("pollChat", ["A1"]); op("messageExtra", [A, "P1"]); op("messageExtra", [A, "A1"]); op("messageExtra", [A, "X1"]); op("messageExtra", [A, "nope"]);
  op("getMessage", [A, "P1"]);
  op("addMessage", [msg(B, "LM1", { rawJid: L, text: "pelo lid" }), true]);
  op("addMessage", [msg(G, "LM2", { participant: L, text: "lid em grupo" }), true]);
  op("lastIncomingIsLid", [B]); op("lastIncomingIsLid", [A]); op("lastIncomingIsLid", [G]); op("lastIncomingIsLid", [D]); op("lastIncomingIsLid", [Z]);

  // --- favoritas e fixadas
  op("setStarred", [A, "A1", true]); op("setStarred", [A, "A1", true]); op("setStarred", [A, "A3", true]); op("setStarred", [A, "A3", false]);
  op("setStarred", [A, "nope", true]); op("setStarred", [Z, "A1", true]); op("listStarred", [300]);
  op("setPin", [A, "A1", T0 + 3_600_000]); op("setPin", [A, "A3", T0 + 7_200_000]); op("setPin", [A, "A1", T0 + 9_000_000]);
  op("setPin", [A, "A3", null]); op("setPin", [A, "A4", T0 - 1000]); op("setPin", [Z, "x", T0 + 3_600_000]); op("setPin", [Z, "x", null]); // até longe: o Node compara com o Date.now mockado

  // --- ligações
  const at = T0 - 2_000_000;
  const call = (o) => JSON.stringify({ type: "call", video: false, outcome: "ringing", seconds: null, ...o });
  op("addMessage", [msg(A, "CL1", { at, kind: "call", text: "📞 Chamando", extra: call({}) }), true]);
  op("updateCall", [A, "CL1", "📞 Chamada perdida", call({ outcome: "missed" }), true]);
  op("updateCall", [A, "CL1", "📞 Chamada atendida", call({ outcome: "connected", seconds: 30 }), false]);
  op("updateCall", [A, "nope", "x", call({}), true]);
  op("hasCallNear", [A, at]); op("hasCallNear", [A, at + 600_000]); op("hasCallNear", [A, at + 600_000, 660_000]); op("hasCallNear", [Z, at]); op("hasCallNear", [A, at + 170_000]);

  // --- chaves
  op("messageKey", [A, "A1"]); op("messageKey", [A, "A6"]); op("messageKey", [A, "LNK3"]); op("messageKey", [A, "nope"]); op("messageKey", [G, "G3"]);
  op("lastMessageKey", [A]); op("lastMessageKey", [D]); op("oldestMessageKey", [A]); op("oldestMessageKey", [D]);
  op("addMessage", [msg(E, "S1", { kind: "system", text: "criou o grupo" }), true]); op("oldestMessageKey", [E]); op("lastMessageKey", [E]);

  // --- reações e recibos
  op("setReaction", [A, "A1", "me", "👍"]); op("setReaction", [A, "A1", A, "❤️"]); op("setReaction", [A, "A1", A, "😂"]); op("setReaction", [A, "A1", L, "🙏"]);
  op("setReaction", [A, "A1", "me", ""]); op("setReaction", [A, "A1", "nunca", ""]); op("setReaction", [Z, "A1", "me", "👍"]); op("setReaction", [A, "nope", "me", "👍"]);
  op("setReaction", [A, "A3", "me", "👍"]); op("setReaction", [A, "A3", P1, "🔥"]);
  op("addMessage", [msg(G, "GM1", { fromMe: true, text: "msg do grupo", ack: 1 }), true]);
  op("recordReceipt", [G, "GM1", P1, { deliveredAt: T0 }]); op("recordReceipt", [G, "GM1", P2, { readAt: T0 + 1000 }]);
  op("recordReceipt", [G, "GM1", P1, { playedAt: T0 + 2000 }]); op("recordReceipt", [G, "GM1", P1, { readAt: T0 + 5000 }]);
  op("recordReceipt", [G, "GM1", "sem-arroba", {}]); op("recordReceipt", [G, "GM1", "5511888880000@s.whatsapp.net", { deliveredAt: T0 }]);
  op("recordReceipt", [G, "G1", P1, { readAt: T0 }]); op("recordReceipt", [G, "nope", P1, { readAt: T0 }]); op("recordReceipt", [Z, "x", P1, {}]);
  op("messageReceipts", [G, "GM1"]); op("messageReceipts", [G, "G1"]); op("getMessage", [G, "GM1"]);
  op("setReaction", [G, "GM1", P1, "👍"]); op("setPin", [G, "GM1", T0 + 4_000_000]);

  // --- edição, prévia e exclusão
  op("editMessage", [A, "A1", "Olá, preciso de cotação (editado)"]); op("editMessage", [A, "A1", "Olá, preciso de cotação (editado)"]);
  op("editMessage", [A, "nope", "x"]);
  op("addMessage", [msg(B, "B1", { at: T0 + 100_000, text: "última de B" }), true]);
  op("editMessage", [B, "B1", "última de B (editada)"]); op("getChat", [B]);
  op("setAudioPreview", [B, "B1", "🎤 resumo do áudio"]); op("setAudioPreview", [B, "LM1", "não é a última"]); op("getChat", [B]); op("setAudioPreview", [Z, "x", "y"]);
  op("markRevoked", [B, "B1"]); op("markRevoked", [B, "B1"]); op("markRevoked", [B, "nope"]); op("getChat", [B]); op("messageKey", [B, "B1"]);
  op("deleteMessage", [A, "A1"]); op("deleteMessage", [A, "A1"]); op("deleteMessage", [Z, "x"]);
  op("deleteMessage", [G, "GM1"]); op("getChat", [G]); op("listMessages", [G, null, 80]);

  // --- aprendizado do Jev
  const longo = `y${"😀".repeat(400)}z`;
  op("addMessage", [msg(D, "D1", { text: longo }), true]);
  op("recordLabelExample", [D, "Cotação"]);
  op("recordLabelExample", [Z, "Cotação"]); op("recordLabelExample", [E, "Cotação"]);
  for (let i = 0; i < 64; i++) {
    const jid = `55119900${String(i).padStart(5, "0")}@s.whatsapp.net`;
    op("ensureChat", [jid, {}]); op("addMessage", [msg(jid, `E${i}`, { text: `exemplo ${i}` }), true]); op("recordLabelExample", [jid, i % 3 ? "Reserva" : "Cotação"]);
  }
  op("recordLabelExample", [A, "Etiqueta que não existe"]);
  op("labelExamples", [Z, 10]); op("labelExamples", [A, 3]); op("labelExamples", [A]); op("labelExamples", [A, 0]);

  // --- rascunho pendente
  op("setPendingDraft", [Z, { text: "x", source: "claude" }]);
  op("setPendingDraft", [A, { text: "rascunho", source: "claude" }]); op("getPendingDraft", [A]); op("getChat", [A]);
  op("setPendingDraft", [A, { text: "com mídia", quotedId: "A3", source: "mcp", media: { body: [0, 1, 2, 255], mimetype: "image/png", fileName: "a.png" } }]);
  op("getPendingDraft", [A]);
  op("setPendingDraft", [B, { text: "mídia vazia", source: "claude", media: { body: [], mimetype: "image/png", fileName: "b.png" } }]); op("getPendingDraft", [B]);
  op("getPendingDraft", [Z]); op("getPendingDraft", [D]); op("clearPendingDraft", [A]); op("clearPendingDraft", [A]); op("clearPendingDraft", [Z]);
  op("setPendingDraft", [C, { text: "", source: "claude" }]); op("getPendingDraft", [C]);

  // --- lembretes e adiados
  op("updateChat", [A, { status: "resolvida" }]);
  const r1 = op("addReminder", [A, T0 - 1000, "  ligar de volta  "]);
  const r2 = op("addReminder", [A, T0 + 1_000_000_000, "no futuro"]);
  const r3 = op("addReminder", [B, T0 - 5000, "   "]);
  const r4 = op("addReminder", [C, T0 - 2000, "para apagar"]);
  op("addReminder", [Z, T0, "sem conversa"]);
  op("listReminders", [A]); op("listReminders", [Z]); op("getChat", [A]);
  op("finishReminder", [ref(r4, "id"), "done"]); op("finishReminder", [ref(r4, "id"), "delete"]); op("finishReminder", [999999, "done"]);
  op("fireDueReminders"); op("fireDueReminders"); op("listReminders", [A]); op("finishReminder", [ref(r2, "id"), "done"]); op("listReminders", [A]);
  op("finishReminder", [ref(r1, "id"), "delete"]); op("finishReminder", [ref(r3, "id"), "done"]);
  op("updateChat", [B, { snoozedUntil: T0 - 5000, archived: true }]); op("updateChat", [C, { snoozedUntil: T0 + 5_000_000_000 }]);
  op("wakeSnoozed"); op("wakeSnoozed"); op("getChat", [B]); op("getChat", [C]);

  // --- fotos
  op("getPhoto", [A]); op("setPhoto", [A, "a.jpg"]); op("getPhoto", [A]); op("setPhoto", [A, null]); op("getPhoto", [A]); op("setPhoto", [Z, "z.jpg"]);
  op("forgetPhoto", [A]); op("forgetPhoto", [Z]); op("getPhoto", [A]);

  // --- LID: renomeia, funde, nome por LID
  op("setNames", [L, { push: "Lid Push" }]); op("ensureChat", [L, {}]);
  op("addMessage", [msg(L, "L1", { rawJid: L, text: "via lid" }), true]);
  op("recordAiUsage", [ai({ chatJid: L })]); op("addReminder", [L, T0 + 1_000_000_000, "lembrete do lid"]);
  op("setPendingDraft", [L, { text: "rascunho no lid", source: "claude" }]);
  op("setReaction", [A, "A3", L, "🙏"]); op("setReaction", [A, "A3", PN, "🙌"]);
  op("pnForLid", [L]); op("lidForPn", [PN]); op("getChat", [PN]);
  op("mapLid", [L, PN]); op("getChat", [L]); op("getChat", [PN]); op("pnForLid", [L]); op("lidForPn", [PN]); op("lidForPn", ["nope"]); op("pnForLid", ["nope"]);
  op("getMessage", [A, "A3"]); op("mapLid", [L, PN]);
  op("ensureChat", [PN2, {}]); op("addMessage", [msg(PN2, "M1", { text: "do número", at: T0 - 100_000 }), true]);
  op("addMessage", [msg(PN2, "DUP", { text: "dup no número", at: T0 - 90_000 }), true]);
  op("setNote", [PN2, null]); op("ensureChat", [L2, {}]);
  op("addMessage", [msg(L2, "DUP", { rawJid: L2, text: "dup no lid", at: T0 - 80_000 }), true]);
  op("addMessage", [msg(L2, "L2M1", { rawJid: L2, text: "mais nova no lid", at: T0 - 10_000 }), true]);
  op("addMessage", [msg(L2, "L2M2", { rawJid: L2, text: "enviada do lid", fromMe: true, at: T0 - 9_000 }), true]);
  op("setReaction", [L2, "L2M1", "me", "👍"]); op("setReaction", [PN2, "DUP", "me", "👍"]); op("setReaction", [L2, "DUP", "me", "👎"]);
  op("updateChat", [L2, { extraLabels: ["Reserva"] }]); op("updateChat", [PN2, { extraLabels: ["Reserva"] }]);
  op("addMessage", [msg(L2, "PV", { rawJid: L2, kind: "poll", text: "enquete", extra: JSON.stringify(poll) }), true]);
  op("recordVote", [L2, "PV", "me", ["8h"]]); op("setPin", [L2, "L2M1", T0 + 5_000_000]);
  op("addReminder", [L2, T0 + 1_000_000_000, "do lid 2"]); op("recordAiUsage", [ai({ chatJid: L2 })]);
  op("setNote", [L2, "nota do lid"]); op("setNames", [L2, { saved: "Salvo L2", push: "Push L2" }]);
  op("setPendingDraft", [L2, { text: "rascunho lid 2", source: "claude" }]);
  op("getChat", [L2]); op("getChat", [PN2]);
  op("mapLid", [L2, PN2]); op("getChat", [L2]); op("getChat", [PN2]); op("listMessages", [PN2, null, 80]); op("getPendingDraft", [PN2]);
  op("setNames", ["999000@lid", { push: "Só no lid", saved: "Agenda lid" }]); op("mapLid", ["999000@lid", PN3]); op("getChat", [PN3]); op("contactName", [PN3]); op("savedName", [PN3]);
  op("ensureChat", [PN3, {}]); op("getChat", [PN3]);
  op("clearSavedName", [PN3]); op("clearSavedName", [Z]); op("savedName", [PN3]); op("listContacts");

  // --- respostas rápidas e etiquetas locais
  op("saveQuickReplies", [[{ shortcut: "/oi", text: "Olá!" }, { shortcut: "/tks", text: "Obrigado" }]]); op("listQuickReplies");
  op("saveQuickReplies", [[{ shortcut: "/a", text: "1" }, { shortcut: "/a", text: "2" }]]); op("listQuickReplies");
  op("saveQuickReplies", [[]]); op("listQuickReplies");
  op("listLabels");
  op("saveLabels", [[{ name: "Cotação", description: "d1" }, { name: "Reserva", description: "d2", waId: "WA1" }, { name: "Operação", description: "d3", waId: null }, { name: "Financeiro", description: "d4" }, { name: "Pessoal", description: "d5" }, { name: "Outros", description: "d6" }]]);
  op("saveLabels", [[{ name: "Cotação", description: "d1" }, { name: "Reserva", description: "d2 novo" }, { name: "Operação", description: "d3" }, { name: "Financeiro", description: "d4" }, { name: "Pessoal", description: "d5" }, { name: "Outros", description: "d6" }]]);
  op("saveLabels", [[{ name: "X", description: "a" }, { name: "X", description: "b" }]]); op("listLabels");
  op("updateChat", [B, { label: "Pessoal", extraLabels: ["Outros", "Financeiro"] }]); op("recordLabelExample", [B, "Pessoal"]);
  op("saveLabels", [[{ name: "Cotação", description: "d1" }, { name: "Reserva", description: "d2" }, { name: "Operação", description: "d3" }, { name: "Financeiro", description: "d4" }, { name: "Outros", description: "d6" }]]);
  op("getChat", [B]); op("labelExamples", [Z, 20]);

  // --- etiquetas do WhatsApp Business
  op("listWaLabels");
  op("applyWaLabel", [{ id: "WA2", name: "Cotacao", color: 3, predefinedId: 4 }]);     // liga pelo nome sem acento
  op("applyWaLabel", [{ id: "WA2", name: "Cotacao", color: 3, predefinedId: 4 }]);     // já ligada com mesmo nome
  op("applyWaLabel", [{ id: "WA2", name: "Orçamento", color: null, predefinedId: "7" }]); // renomeia em cascata
  op("applyWaLabel", [{ id: "WA2", name: "Reserva" }]);                                // nome já existe: não mistura
  op("applyWaLabel", [{ id: "WA3", name: "   " }]); op("applyWaLabel", [{ id: "WA4", name: "Sem local", deleted: false }]);
  op("applyWaLabel", [{ id: "WA5", name: "Apagada", deleted: true }]); op("applyWaLabel", [{ id: "WA1", name: "Reserva", deleted: true }]);
  op("applyWaLabel", [{ id: "WA6", name: "Operação" }]);
  op("listLabels"); op("listWaLabels"); op("getChat", [A]);
  op("applyWaAssociation", [A, "WA6", true]); op("applyWaAssociation", [A, "WA6", true]); op("applyWaAssociation", [A, "WA2", true]); op("applyWaAssociation", [A, "WA2", true]);
  op("applyWaAssociation", [D, "WA2", true]); op("applyWaAssociation", [A, "nope", true]); op("applyWaAssociation", [Z, "WA2", true]);
  op("getChat", [A]); op("applyWaAssociation", [A, "WA6", false]); op("getChat", [A]); op("applyWaAssociation", [A, "WA6", false]);
  op("applyWaAssociation", [A, "WA2", false]); op("applyWaAssociation", [A, "WA2", false]); op("getChat", [A]); op("applyWaAssociation", [C, "WA2", false]);
  op("waLabelDiff", [{ label: "Operação", extraLabels: ["Orçamento"] }, { label: "Orçamento", extraLabels: [] }]);
  op("waLabelDiff", [{ label: null, extraLabels: [] }, { label: "Operação", extraLabels: ["Orçamento", "Operação"] }]);
  op("waLabelDiff", [{ label: "Pessoal", extraLabels: ["Operação"] }, { label: "Pessoal", extraLabels: ["Operação"] }]);
  for (let i = 0; i < 36; i++) op("applyWaLabel", [{ id: `IMP${i}`, name: i === 3 ? "Orçamento" : i === 4 ? "Financeiro" : `Importada ${i}`, color: i, deleted: i === 5 }]);
  op("applyWaLabel", [{ id: "IMPX", name: "financeiro" }]);
  op("importWaLabels"); op("importWaLabels"); op("listLabels"); op("listWaLabels");

  // --- gastos com IA
  const rows = [
    ai({}), ai({ ok: false, label: null, confidence: null, needsReply: null, urgent: null, costUsd: 0.0001 }),
    ai({ provider: "deepseek", kind: "rascunho", chatJid: B, model: "deepseek-v4-pro", costUsd: 0.001234, label: null, confidence: null }),
    ai({ provider: "claude", kind: "resumo", chatJid: A, model: "claude-sonnet-5-5", costUsd: 0.0071, label: null }),
    ai({ provider: "claude", kind: "classificar", chatJid: A, model: "claude-opus", costUsd: 0 }),
    ai({ provider: "claude", kind: "classificar", chatJid: B, model: "claude-haiku", costUsd: 0, label: "Reserva", confidence: 0.7, needsReply: 0, urgent: 1 }),
    ai({ provider: "claude", kind: "rascunho", chatJid: B, model: "claude-desconhecido", costUsd: 0 }),
    ai({ provider: "claude", kind: "rascunho", chatJid: null, model: "", costUsd: 0 }),
    ai({ provider: "local", kind: "classificar", chatJid: C, model: "local", costUsd: 0, label: "Reserva", confidence: 0.55, needsReply: 0.5, urgent: 0.5 }),
    ai({ provider: "jev", kind: "vigilancia", chatJid: null, model: "jev-1", label: null }),
    ai({ chatJid: "ghost@g.us", label: "Cotação" }), ai({ chatJid: "5511777770000@s.whatsapp.net", label: "Cotação" }),
    ai({ at: Date.UTC(2026, 5, 1, 2, 59, 59) }), ai({ at: Date.UTC(2026, 5, 1, 3, 0, 0), costUsd: 0.3 }), ai({ at: Date.UTC(2028, 1, 29, 12), costUsd: 0.2 }),
    ai({ at: Date.UTC(2026, 11, 31, 23, 0, 0), costUsd: 0.1 }), ai({ at: Date.UTC(2025, 0, 1, 2, 0, 0), costUsd: 0.1 }),
  ];
  for (const r of rows) op("recordAiUsage", [r]);
  for (let i = 0; i < 40; i++) op("recordAiUsage", [ai({ at: T0 - i * 7_200_000, costUsd: 0.1 + i * 0.0137, usage: { inputTokens: 1000 + i, outputTokens: 7 * i, cachedTokens: i % 5 }, label: i % 2 ? "Reserva" : "Cotação", chatJid: [A, B, C][i % 3] }) ]);
  op("aiUsageSummary", [null, 5.5, null]); op("aiUsageSummary", [T0 - 7_200_000 * 10, 5, null]); op("aiUsageSummary", [null, 5.5, "claude"]);
  op("aiUsageSummary", [null, 5.5, "jev"]); op("aiUsageSummary", [null, 5.5, "deepseek"]); op("aiUsageSummary", [null, 5.5, "local"]);
  op("aiUsageSummary", [T0 + 1e12, 5.5, null]); op("aiUsageSummary", [T0 + 1e12, 5.5, "claude"]); op("getChat", [A]); op("listChats", [5000]);

  // --- vigilância
  op("vigilanciaNivel", ["OS1"]); op("vigilanciaRegistrar", ["OS1", "t30", T0 + 1000, T0]); op("vigilanciaNivel", ["OS1"]);
  op("vigilanciaRegistrar", ["OS1", "t10", T0 + 1000, T0 + 5]); op("vigilanciaNivel", ["OS1"]); op("vigilanciaRegistrar", ["OS2", "t30", T0 + 99_000, T0]);
  op("vigilanciaLimpar", [T0 + 2000]); op("vigilanciaNivel", ["OS1"]); op("vigilanciaNivel", ["OS2"]); op("vigilanciaLimpar", [T0 + 2000]);
  op("geocacheGet", ["Rua A, 1"]); op("geocacheSet", ["Rua A, 1", { lat: -23.55, lon: -46.63 }, T0]); op("geocacheGet", ["Rua A, 1"]);
  op("geocacheSet", ["Rua A, 1", { lat: -22, lon: -47.5 }, T0 + 1]); op("geocacheGet", ["Rua A, 1"]);

  // --- apagar conversa, trocar de conta
  mark();
  op("deleteChat", [C]); op("deleteChat", [C]); op("getChat", [C]); op("getPendingDraft", [C]); op("listReminders", [C]);
  op("setKeepArchived", [false]); op("updateChat", [E, { archived: true }]); op("addMessage", [msg(E, "K1", { text: "chegou arquivada" }), true]); op("getChat", [E]);
  op("setKeepArchived", [true]); op("updateChat", [E, { archived: true }]); op("addMessage", [msg(E, "K2", { text: "chegou arquivada 2" }), true]); op("getChat", [E]);
  op("addMessage", [msg(E, "K3", { text: "minha", fromMe: true }), true]); op("addMessage", [msg(E, "K4", { text: "chamada perdida", kind: "call", extra: call({}) }), true]);
  op("updateCall", [E, "K4", "perdida", call({ outcome: "missed" }), true]); op("getChat", [E]);
  op("switchAccount", ["5511111111111"]); op("switchAccount", ["5511111111111"]); op("setSetting", ["contacts_backfill", "1"]); op("listSettings");
  op("switchAccount", ["5522222222222"]); op("listSettings"); op("listChats", [5000]); op("listLabels"); op("listWaLabels"); op("listContacts");
  op("switchAccount", ["5522222222222"]); op("ensureChat", [A, {}]); op("addMessage", [msg(A, "N1", { text: "depois da troca" }), true]);
  op("search", ["troca", 50]); op("search", ["Aguardando", 50]); op("searchInChat", [A, "troca", 500]); op("listMessagesAround", [A, "N1", 20, 1000]);
  op("clearConversations"); op("listChats", [5000]); op("listSettings"); op("switchAccount", ["5533333333333"]);

  function ai(o) {
    return { at: T0 - 3_600_000, provider: "jev", kind: "classificar", chatJid: A, model: "jev-1", usage: { inputTokens: 100, outputTokens: 20, cachedTokens: 10 }, costUsd: 0.0004, label: "Cotação", confidence: 0.9, needsReply: 1, urgent: 0, ok: true, ...o };
  }
}

/** Operações a partir de uma cópia de banco real: escolhe conversas e mensagens existentes e exercita cada método. */
function buildReal(path) {
  const db = new DatabaseSync(path, { readOnly: true });
  const all = (sql, ...a) => db.prepare(sql).all(...a);
  const one = (sql, ...a) => db.prepare(sql).get(...a);
  const chats = [
    ...all("select jid from chats where last_at > 0 order by last_at desc limit 6"),
    ...all("select jid from chats where jid like '%@g.us' and last_at > 0 order by last_at desc limit 2"),
    ...all("select jid from chats where unread > 0 order by last_at desc limit 2"),
    ...all("select jid from chats where jid like '%@lid' limit 2"),
  ].map((r) => r.jid);
  const uniq = [...new Set(chats)];
  const NEW = "5511900000000@s.whatsapp.net";
  op("listLabels"); const labels = all("select name from labels").map((r) => r.name);
  op("aiUsageSummary", [null, 5.5, null]); for (const p of ["jev", "deepseek", "claude", "local"]) op("aiUsageSummary", [null, 5.5, p]);
  op("aiUsageSummary", [T0 - 30 * 86_400_000, 5.5, null]); op("listStickers", [40]); op("listStarred", [300]); op("listSettings"); op("listWaLabels");
  uniq.forEach((jid, n) => {
    const last = one("select id, at, text, from_me from messages where chat_jid = ? and kind = 'text' and deleted_at is null order by at desc, rowid desc limit 1", jid);
    const mine = one("select id from messages where chat_jid = ? and from_me = 1 and deleted_at is null order by at desc limit 1", jid);
    const old = one("select id, at from messages where chat_jid = ? and kind = 'text' and deleted_at is null order by at asc limit 1", jid);
    const poll = one("select id from messages where chat_jid = ? and kind = 'poll' limit 1", jid);
    const call = one("select id, at from messages where chat_jid = ? and kind = 'call' limit 1", jid);
    op("getChat", [jid]); op("exportRows", [jid]); op("lastMessageKey", [jid]); op("oldestMessageKey", [jid]);
    for (const g of ["visual", "docs", "links"]) op("listMedia", [jid, g, null, {}, 60]);
    op("listMedia", [jid, "links", null, { q: "http", from: "them" }, 20]);
    op("getPendingDraft", [jid]); op("getPhoto", [jid]); op("listReminders", [jid]); op("lastIncomingIsLid", [jid]); op("labelExamples", [jid, 10]);
    op("markRead", [jid]); op("markReadElsewhere", [jid, last ? [last.id] : [], null]); op("clearMarkedUnread", [jid]);
    if (last) {
      op("messageKey", [jid, last.id]); op("messageText", [jid, last.id]); op("messageExtra", [jid, last.id]); op("getMediaRef", [jid, last.id]); op("pollRef", [jid, last.id]);
      op("setStarred", [jid, last.id, true]); op("setReaction", [jid, last.id, "me", "👍"]); op("setReaction", [jid, last.id, "me", ""]);
      op("setPin", [jid, last.id, T0 + 3_600_000]); op("editMessage", [jid, last.id, `${last.text} (editado)`]); op("setAudioPreview", [jid, last.id, "🎤 resumo"]);
      op("setSentAt", [jid, last.id, last.at + 1]); op("setAck", [jid, last.id, 3]); op("recordReceipt", [jid, last.id, "5511999990009@s.whatsapp.net", { readAt: T0 }]);
      op("messageReceipts", [jid, last.id]); op("rawMessage", [last.id]); op("setStarred", [jid, last.id, false]); op("setPin", [jid, last.id, null]);
    }
    if (mine) { op("messageReceipts", [jid, mine.id]); op("recordReceipt", [jid, mine.id, "5511999990009@s.whatsapp.net", { playedAt: T0 }]); op("setAck", [jid, mine.id, 4]); }
    if (poll) { op("recordVote", [jid, poll.id, "me", ["x"]]); op("recordVote", [jid, poll.id, "me", []]); op("getMessage", [jid, poll.id]); }
    if (call) { op("updateCall", [jid, call.id, "📞 Chamada perdida", JSON.stringify({ type: "call", video: false, outcome: "missed" }), true]); op("hasCallNear", [jid, call.at]); }
    if (n % 2 === 0) {
      op("updateChat", [jid, { status: "aguardando", pinned: true, archived: false, mutedUntil: null, markedUnread: true, ...(labels[0] ? { label: labels[0], extraLabels: labels.slice(1, 3) } : {}) }]);
      op("setNote", [jid, "nota de teste"]); op("setEphemeral", [jid, 86400]); op("setNames", [jid, { push: "Push teste" }]);
      op("saveClassification", [jid, { label: labels[0] ?? "Outros", confidence: 0.8, needsReply: 1, urgent: 0 }]); op("raisePriority", [jid, "teste"]);
      op("saveClassificationError", [jid, "erro de teste"]); op("setPendingDraft", [jid, { text: "rascunho", source: "claude", media: { body: [1, 2, 3], mimetype: "image/png", fileName: "a.png" } }]);
      op("getPendingDraft", [jid]); op("clearPendingDraft", [jid]);
      const rem = op("addReminder", [jid, T0 - 1000, "  lembrar  "]); op("fireDueReminders"); op("finishReminder", [ref(rem, "id"), "done"]);
      op("updateChat", [jid, { snoozedUntil: T0 - 1 }]); op("wakeSnoozed");
      op("recordAiUsage", [{ at: T0, provider: "claude", kind: "resumo", chatJid: jid, model: "claude-opus", usage: { inputTokens: 10, outputTokens: 5, cachedTokens: 1 }, costUsd: 0, label: null, confidence: null, needsReply: null, urgent: null, ok: true }]);
    }
    op("addMessage", [msg(jid, `PARITY-${n}`, { at: T0 - 1000, text: "mensagem nova de teste", rawJid: jid }), true]);
    op("addMessage", [msg(jid, `PARITY-${n}`, { at: T0 - 1000 }), true]);
    if (old && n % 3 === 0) { op("markRevoked", [jid, old.id]); op("deleteMessage", [jid, old.id]); }
  });
  for (const jid of uniq.filter((j) => j.endsWith("@lid"))) {
    const pn = one("select pn from lid_map where lid = ?", jid)?.pn ?? NEW;
    op("mapLid", [jid, pn]); op("getChat", [pn]);
  }
  op("openChat", [NEW]); op("addMessage", [msg(NEW, "N1", { text: "nova conversa" }), false]); op("getChat", [NEW]);
  const lbl = op("listLabels"); op("saveLabels", [ref(lbl)]); op("importWaLabels");
  for (const w of all("select id, name, color from wa_labels limit 8")) op("applyWaLabel", [{ id: w.id, name: `${w.name}`, color: w.color }]);
  op("fireDueReminders"); op("wakeSnoozed"); op("listChats", [5000]);
  const victim = uniq[uniq.length - 1];
  op("deleteChat", [victim]); op("getChat", [victim]); op("listChats", [5000]);
  mark();
  op("switchAccount", ["5599999999999"]); op("listChats", [5000]); op("listSettings");
  db.close();
}

// ---------------------------------------------------------------- execução

const prep = (v) => {
  if (Array.isArray(v)) return v.map(prep);
  if (v && typeof v === "object") {
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, (k === "raw" || k === "body") && Array.isArray(x) && x.every((n) => Number.isInteger(n)) ? Uint8Array.from(x) : prep(x)]));
  }
  return v;
};
const norm = (v) => (v === undefined ? null : JSON.parse(JSON.stringify(v, (_k, x) => (x instanceof Uint8Array ? Array.from(x) : x && x.type === "Buffer" && Array.isArray(x.data) ? x.data : x))));
const deref = (v, done) => {
  if (Array.isArray(v)) return v.map((x) => deref(x, done));
  if (v && typeof v === "object") {
    const ks = Object.keys(v);
    if (ks.length === 1 && ks[0] === "$ref") {
      const [i, key] = v.$ref;
      return key === null ? done[i] : (done[i]?.[key] ?? null);
    }
    return Object.fromEntries(ks.map((k) => [k, deref(v[k], done)]));
  }
  return v;
};

function runNode(dbPath, list, offset = 0) {
  const store = new Store(dbPath);
  const real = Date.now;
  const out = Array(offset).fill(null);
  for (const o of list) {
    Date.now = () => o.now;
    const args = prep(deref(o.args, out));
    let r;
    try {
      if (o.method === "setKeepArchived") store.keepArchived = args[0];
      else if (typeof store[o.method] !== "function") throw new Error(`método inexistente no Node: ${o.method}`);
      else r = store[o.method](...args);
    } catch (e) {
      r = { __error: String(e?.message ?? e) };
    }
    out.push(norm(r));
  }
  Date.now = real;
  store.db.close();
  return out.slice(offset);
}

/** Reindexa os $ref de uma fatia de operações, que o Rust recebe como arquivo próprio. */
const rebase = (v, start) => (Array.isArray(v) ? v.map((x) => rebase(x, start)) : v && typeof v === "object" ? (v.$ref ? { $ref: [v.$ref[0] - start, v.$ref[1]] } : Object.fromEntries(Object.entries(v).map(([k, x]) => [k, rebase(x, start)]))) : v);

function runRust(dbPath, list, start = 0) {
  list = list.map((o) => ({ ...o, args: rebase(o.args, start) }));
  const file = join(dir, "ops.json");
  writeFileSync(file, JSON.stringify(list));
  const r = spawnSync(bin, [dbPath, file], { maxBuffer: 1 << 30, encoding: "utf8", windowsHide: true });
  if (r.status !== 0) throw new Error(`ops saiu com ${r.status}: ${r.stderr}`);
  return JSON.parse(r.stdout);
}

/** JSON canônico: chaves ordenadas, para a comparação não depender da ordem dos campos. */
const canon = (v) => (Array.isArray(v) ? `[${v.map(canon).join(",")}]` : v && typeof v === "object" ? `{${Object.keys(v).sort().map((k) => `${JSON.stringify(k)}:${canon(v[k])}`).join(",")}}` : JSON.stringify(v));
const isErr = (v) => v && typeof v === "object" && Object.keys(v).length === 1 && "__error" in v;

function dump(dbPath) {
  const db = new DatabaseSync(dbPath, { readOnly: true });
  const tables = db.prepare("select name from sqlite_master where type = 'table' and name not like 'sqlite_%' and name not like 'messages_fts_%' order by name").all().map((r) => r.name);
  const out = {};
  for (const t of tables) {
    const cols = db.prepare(`pragma table_info("${t}")`).all().map((c) => c.name);
    const expr = cols.map((c) => `quote("${c}")`).join(" || '|' || ");
    out[t] = db.prepare(`select rowid, ${expr} as row from "${t}" order by rowid`).all().map((r) => `${r.rowid}|${r.row}`);
  }
  db.close();
  return out;
}

/** Caminho do primeiro campo diferente, para achar a divergência em retornos grandes. */
const firstDiff = (a, b, path = "") => {
  if (canon(a) === canon(b)) return null;
  if (a && b && typeof a === "object" && typeof b === "object") {
    for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) {
      const d = firstDiff(a[k], b[k], `${path}.${k}`);
      if (d) return d;
    }
  }
  return `${path}: node=${short(a, 80)} rust=${short(b, 80)}`;
};
const short = (v, n = 400) => { const s = JSON.stringify(v) ?? "undefined"; return s.length > n ? `${s.slice(0, n)}…` : s; };

// ---------------------------------------------------------------- principal

if (realDb) buildReal(realDb); else buildSynthetic();

const base = join(dir, "base.db");
if (realDb) copyFileSync(realDb, base);
else new Store(base).db.close(); // banco vazio criado pelo Store do Node
const nodeDb = join(dir, "node.db"), rustDb = join(dir, "rust.db");
for (const f of [nodeDb, rustDb]) {
  copyFileSync(base, f);
  for (const ext of ["-wal", "-shm"]) if (existsSync(base + ext)) copyFileSync(base + ext, f + ext);
}

let diffs = 0, retDiffs = 0, rows = 0, tNode = 0, tRust = 0;
const show = (msg) => { diffs++; if (verbose || diffs <= 60) console.log(msg); };
const nodeOut = [], rustOut = [];
// markRead devolve as chaves sem ORDER BY: a ordem depende do plano do SQLite, então compara como conjunto.
const sortKeys = (o, v) => (o.method === "markRead" && Array.isArray(v) ? [...v].sort((x, y) => (x.id < y.id ? -1 : 1)) : v);

function compareDumps(label) {
  const dn = dump(nodeDb), dr = dump(rustDb);
  for (const t of new Set([...Object.keys(dn), ...Object.keys(dr)])) {
    const a = dn[t] ?? [], b = dr[t] ?? [];
    rows += a.length;
    if (canon(a) === canon(b)) continue;
    const sa = new Set(a), sb = new Set(b);
    const onlyN = a.filter((x) => !sb.has(x)), onlyR = b.filter((x) => !sa.has(x));
    show(`tabela ${t} (${label}): node ${a.length} linhas, rust ${b.length}; só no node ${onlyN.length}, só no rust ${onlyR.length}`);
    for (const x of onlyN.slice(0, verbose ? 50 : 3)) console.log(`   node: ${x.slice(0, 300)}`);
    for (const x of onlyR.slice(0, verbose ? 50 : 3)) console.log(`   rust: ${x.slice(0, 300)}`);
  }
}

const slices = checkpoint === null ? [[0, ops.length, "final"]] : [[0, checkpoint, "antes da troca de conta"], [checkpoint, ops.length, "final"]];
for (const [from, to, label] of slices) {
  const list = ops.slice(from, to);
  let t = Date.now();
  const a = runNode(nodeDb, list, from);
  tNode += Date.now() - t; t = Date.now();
  const b = runRust(rustDb, list, from);
  tRust += Date.now() - t;
  nodeOut.push(...a); rustOut.push(...b);
  list.forEach((o, k) => {
    if (isErr(a[k]) && isErr(b[k])) return; // erro nos dois lados: só a presença conta
    if (canon(sortKeys(o, a[k])) !== canon(sortKeys(o, b[k]))) { retDiffs++; show(`#${from + k} ${o.method}(${short(o.args, 160)})\n   em ${firstDiff(sortKeys(o, a[k]), sortKeys(o, b[k]))}`); }
  });
  compareDumps(label);
}

// Cobertura: cada método do Store do Node precisa ter ao menos um caso.
const covered = new Set(ops.map((o) => o.method));
// Auxiliares internos (sem efeito próprio): ficam cobertos pelos métodos públicos que os usam.
const skip = new Set(["constructor", "q", "tx", "migrateUsageProviders", "setupSearch", "getSetting", "setSetting", "ftsMatch", "decorate", "pollResults", "refreshLast", "refreshPreview", "reactionsOf", "personName", "stripAuthor"]);
const missing = Object.getOwnPropertyNames(Store.prototype).filter((m) => !skip.has(m) && !covered.has(m));
const perMethod = {};
ops.forEach((o, i) => { const e = perMethod[o.method] ??= { n: 0, nulos: 0, erros: 0 }; e.n++; if (isErr(nodeOut[i])) e.erros++; else if (nodeOut[i] === null || nodeOut[i] === false) e.nulos++; });
if (verbose) console.table(perMethod);

console.log(`\n${ops.length} operações, ${rows} linhas nas tabelas finais (node ${tNode} ms, rust ${tRust} ms)`);
console.log(`métodos do Store sem caso: ${missing.length ? missing.join(", ") : "nenhum"}`);
console.log(`erros nos dois lados (esperados nas bordas): ${Object.values(perMethod).reduce((s, e) => s + e.erros, 0)}`);
console.log(`diferenças: ${diffs} (retornos ${retDiffs}, tabelas ${diffs - retDiffs})`);
if (!flag("--keep")) rmSync(dir, { recursive: true, force: true });
else console.log(`bancos mantidos em ${dir}`);
// No modo real a cobertura é parcial de propósito (a suíte sintética cobre todos os métodos).
process.exit(diffs || (!realDb && missing.length) ? 1 : 0);
