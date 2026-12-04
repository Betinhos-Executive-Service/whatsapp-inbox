import assert from "node:assert/strict";
import { test } from "node:test";
import { Store } from "../server/db.ts";
import { buildState } from "../server/jev.ts";
import { extractMedia } from "../server/text.ts";

const PN = "5511999990000@s.whatsapp.net";
const OTHER = "5511888880000@s.whatsapp.net";

test("mídia: referência guardada no banco, sem chave na mensagem que vai para a tela", () => {
  const ref = extractMedia({ imageMessage: { mediaKey: new Uint8Array([1, 2, 3]), directPath: "/v/x", mimetype: "image/jpeg; codecs", fileLength: 10 } });
  assert.equal(ref?.type, "image");
  assert.equal(ref?.mimetype, "image/jpeg");
  assert.equal(extractMedia({ imageMessage: { caption: "sem chave" } }), null);
  assert.equal(extractMedia({ conversation: "oi" }), null);
  const s = new Store(":memory:");
  const r = s.addMessage({ chatJid: PN, id: "a", rawJid: PN, fromMe: false, at: 1, text: "[Imagem]", kind: "image", media: JSON.stringify(ref) }, true);
  assert.deepEqual(r?.message.media, { type: "image", mimetype: "image/jpeg", fileName: null, size: 10, seconds: null, ptt: false, waveform: null, album: null });
  assert.ok(!JSON.stringify(r?.message).includes("mediaKey"));
  assert.ok(s.getMediaRef(PN, "a")?.includes("mediaKey"));
});

test("Jev aprende com a etiqueta escolhida à mão (exemplo de outra conversa, até 2 por etiqueta)", () => {
  const s = new Store(":memory:");
  const add = (jid: string, id: string, text: string) => s.addMessage({ chatJid: jid, id, rawJid: jid, fromMe: false, at: Number(id.length), text, kind: "text" }, false);
  add(OTHER, "1", "Quanto fica um carro executivo para Campinas?");
  s.updateChat(OTHER, { label: "Cotação" });
  add(PN, "1", "oi");
  s.updateChat(PN, { label: "Reserva" });
  assert.deepEqual(s.labelExamples(PN), [{ label: "Cotação", snippet: "Quanto fica um carro executivo para Campinas?" }]);
  const state = JSON.parse(buildState("Ana", [], new Date(0), s.labelExamples(PN)));
  assert.equal(state.exemplos_de_etiquetas_corrigidas_pelo_usuario[0].etiqueta, "Cotação");
});

test("mídias do perfil: fotos/vídeos e documentos separados, mais recentes primeiro, com paginação", () => {
  const s = new Store(":memory:");
  const add = (id: string, at: number, type: string) =>
    s.addMessage({ chatJid: PN, id, rawJid: PN, fromMe: false, at, text: `[${type}]`, kind: type, media: JSON.stringify({ type, mimetype: "x/y", mediaKey: "k", directPath: "/p" }) }, false);
  add("img", 1, "image");
  add("vid", 2, "video");
  add("doc", 3, "document");
  add("aud", 4, "audio");
  s.addMessage({ chatJid: PN, id: "txt", rawJid: PN, fromMe: false, at: 5, text: "oi", kind: "text" }, false);
  assert.deepEqual(s.listMedia(PN, "visual", null).map((m) => m.id), ["vid", "img"]);
  assert.deepEqual(s.listMedia(PN, "docs", null).map((m) => m.id), ["doc"]);
  assert.deepEqual(s.listMedia(PN, "visual", 2).map((m) => m.id), ["img"]);
  assert.deepEqual(s.listMedia(OTHER, "visual", null), []);
});

test("mídias da conversa: links, busca por nome do arquivo e filtro enviado/recebido", () => {
  const s = new Store(":memory:");
  const doc = (id: string, at: number, fileName: string, fromMe: boolean) =>
    s.addMessage({ chatJid: PN, id, rawJid: PN, fromMe, at, text: `[Documento] ${fileName}`, kind: "document", media: JSON.stringify({ type: "document", mimetype: "application/pdf", fileName, mediaKey: "k", directPath: "/p" }) }, false);
  doc("d1", 1, "Voucher_Itau.pdf", false);
  doc("d2", 2, "Fatura 100%.pdf", true);
  doc("d3", 3, "voucher-azul.pdf", true);
  const text = (id: string, at: number, body: string, fromMe = false) => s.addMessage({ chatJid: PN, id, rawJid: PN, fromMe, at, text: body, kind: "text" }, false);
  text("l1", 4, "Segue o mapa https://maps.app.goo.gl/abc");
  text("l2", 5, "Ana: veja www.betinhos.com.br", true);
  text("t1", 6, "sem link nenhum");
  assert.deepEqual(s.listMedia(PN, "docs", null, { q: "voucher" }).map((m) => m.id), ["d3", "d1"]);
  assert.deepEqual(s.listMedia(PN, "docs", null, { q: "100%" }).map((m) => m.id), ["d2"]);
  assert.deepEqual(s.listMedia(PN, "docs", null, { from: "me" }).map((m) => m.id), ["d3", "d2"]);
  assert.deepEqual(s.listMedia(PN, "docs", null, { from: "them" }).map((m) => m.id), ["d1"]);
  assert.deepEqual(s.listMedia(PN, "links", null).map((m) => m.id), ["l2", "l1"]);
  assert.deepEqual(s.listMedia(PN, "links", null, { q: "maps" }).map((m) => m.id), ["l1"]);
});

test("mídia expirada (404/410): pede reenvio ao celular e baixa de novo pelo caminho novo", async () => {
  const { mkdtempSync, rmSync } = await import("node:fs");
  const { tmpdir } = await import("node:os");
  const { join } = await import("node:path");
  const { loadMedia, isExpiredMedia } = await import("../server/media.ts");
  const dir = mkdtempSync(join(tmpdir(), "media-"));
  const ref = JSON.stringify({ type: "image", mediaKey: "AQID", directPath: "/velho", url: "https://x/velho", mimetype: "image/jpeg", fileName: null, size: 3 });
  const paths: (string | null)[] = [];
  const download = async (r: { directPath: string | null }) => {
    paths.push(r.directPath);
    if (r.directPath === "/velho") throw Object.assign(new Error("gone"), { output: { statusCode: 410 } });
    return Buffer.from("ok");
  };
  let asked = 0;
  const reupload = async () => (asked++, { directPath: "/novo", url: "https://x/novo" });
  try {
    const got = await loadMedia(dir, PN, "m1", ref, reupload, download);
    assert.equal(got.body.toString(), "ok");
    assert.deepEqual(paths, ["/velho", "/novo"]);
    assert.equal(asked, 1);
    // Sem reenvio (export, pré-download), o erro de expirada sobe como antes.
    await assert.rejects(loadMedia(dir, PN, "m2", ref, undefined, download), /gone/);
    // Outro erro (rede, 500) não pede reenvio ao celular.
    const fail = async () => { throw Object.assign(new Error("500"), { output: { statusCode: 500 } }); };
    await assert.rejects(loadMedia(dir, PN, "m3", ref, reupload, fail), /500/);
    assert.equal(asked, 1);
    assert.ok(isExpiredMedia({ status: 404 }) && !isExpiredMedia(new Error("x")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("updateMediaPath: grava o caminho novo e mantém a chave", () => {
  const s = new Store(":memory:");
  s.addMessage({ chatJid: PN, id: "a", rawJid: PN, fromMe: false, at: 1, text: "[Imagem]", kind: "image", media: JSON.stringify({ type: "image", mediaKey: "k", directPath: "/velho", url: "u1", mimetype: "image/jpeg" }) }, true);
  s.updateMediaPath(PN, "a", "/novo", "u2");
  assert.deepEqual(JSON.parse(s.getMediaRef(PN, "a")!), { type: "image", mediaKey: "k", directPath: "/novo", url: "u2", mimetype: "image/jpeg" });
});
