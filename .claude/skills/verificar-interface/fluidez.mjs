// Fluidez das animações, sem WhatsApp: um passeio de 23 passos pelo app (abrir conversa, receber, enviar, abas,
// menu, avisos, Configurações, Nova conversa, imagem, enviar ↔ microfone), cada passo num instante fixo, medindo o
// tempo de cada quadro por requestAnimationFrame. Não instrumenta a página (o animacoes.mjs confere o
// comportamento, e a própria conferência dele custa quadros): aqui só se mede.
//
// Uso: build de produção, servidor no ar com WA_DISABLED=1 e só o seed.ts numa pasta de dados nova (com o
// seed-longo.ts, montar a conversa de 250 mensagens dá quadros longos que não são animação e já existiam);
//   ESTILO=classico|minimal|glass PLAYWRIGHT_CORE=<pasta com node_modules/playwright-core> node fluidez.mjs <saída>
//   CHROMIUM=<executável> usa um navegador já instalado (Chrome ou Edge); INBOX_URL para outra porta;
//   ARGS="--enable-gpu --use-angle=d3d11" passa argumentos ao navegador (para ele usar a placa sem abrir janela).
// Limite (cenário C14 de docs/features/movimento-expressivo/spec.md): nas janelas de animação (1,2 s depois de
// cada passo), nenhum quadro acima de 50 ms e p95 até 20 ms. Sai com código 1 se passar do limite.
// QUADROS=relatar só relata. Sem placa de vídeo (CI, VM) o estilo Vidro não serve de régua: o desfoque de fundo é
// desenhado por software a cada quadro. A saída diz qual renderizador o navegador usou.
// VIDEO=1 ROTULO="Antes": em vez de medir, grava <saída>/vitrine.webm com o rótulo na tela. Como os passos caem
// nos mesmos instantes, dá para montar o antes e o depois lado a lado (o passeio só usa o que existe nos dois).
// Gera <saída>/quadros.json e <saída>/resumo.md.
import { createRequire } from "node:module";
import { mkdirSync, writeFileSync } from "node:fs";
import { deflateSync } from "node:zlib";

const require = createRequire(`${process.env.PLAYWRIGHT_CORE}/node_modules/`);
const { chromium } = require("playwright-core");
const out = process.argv[2];
if (!out) throw new Error("Informe a pasta de saída.");
mkdirSync(out, { recursive: true });
const FRAME_MAX = 50;
const FRAME_P95 = 20;
const url = process.env.INBOX_URL ?? "http://127.0.0.1:38291/";
const ESTILOS = { classico: ["classic", "Clássico"], minimal: ["minimal", "Minimalista"], glass: ["glass", "Vidro"] };
const [uiStyle, styleName] = ESTILOS[process.env.ESTILO ?? "classico"];
const rotulo = `${process.env.ROTULO ?? ""} · ${styleName}`;

const api = (path, body) => fetch(new URL(path, url), body ? { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify(body) } : undefined).then((r) => r.json());
const original = (await api("api/state")).prefs.uiStyle;
await api("api/settings", { prefs: { uiStyle } });

function png(w, h, a, b) {
  const crcTable = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
  const crc = (buf) => { let c = 0xffffffff; for (const x of buf) c = crcTable[(c ^ x) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
  const chunk = (type, data) => { const len = Buffer.alloc(4); len.writeUInt32BE(data.length); const td = Buffer.concat([Buffer.from(type), data]); const c = Buffer.alloc(4); c.writeUInt32BE(crc(td)); return Buffer.concat([len, td, c]); };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2;
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) { const c = y < h / 2 ? a : b; const o = y * (w * 3 + 1); for (let x = 0; x < w; x++) raw.set(c, o + 1 + x * 3); }
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}
const FOTO = png(1200, 800, [30, 120, 200], [240, 170, 40]);

let seq = 0;
const message = (chatJid, id, text, fromMe = false) => ({ chatJid, id, fromMe, at: Date.now() + seq++, text, kind: "text", media: null, contacts: null, quoted: null, deleted: false, sender: null, ack: fromMe ? 0 : null, editedAt: null, reactions: [], extra: null, poll: null, starred: false, forwarded: 0 });

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: (process.env.ARGS ?? "").split(" ").filter(Boolean) });
// Gravar pesa nos quadros: ou mede, ou grava.
const medir = !process.env.VIDEO;
const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, locale: "pt-BR", colorScheme: "light", ...(medir ? {} : { recordVideo: { dir: out, size: { width: 1280, height: 800 } } }) });
await ctx.grantPermissions(["clipboard-read", "clipboard-write"]);
const p = await ctx.newPage();
p.setDefaultTimeout(3500);
const t0 = Date.now();
// "Conectado" só na tela (o servidor roda sem WhatsApp): o estado que chega pelo fluxo de eventos também.
await p.addInitScript(() => {
  const fix = (o) => { const c = o.connection ?? o; c.status = "conectado"; return o; };
  const add = EventSource.prototype.addEventListener;
  EventSource.prototype.addEventListener = function (t, fn, ...r) {
    if (t === "state") return add.call(this, t, (e) => fn({ data: JSON.stringify(fix(JSON.parse(e.data))) }), ...r);
    if (t === "connection") return add.call(this, t, (e) => fn({ data: JSON.stringify(fix({ connection: JSON.parse(e.data) }).connection) }), ...r);
    return add.call(this, t, fn, ...r);
  };
});
const sent = [];
let fotoJid = null;
if (medir) await p.addInitScript(() => {
  window.__f = []; window.__m = [];
  let last = performance.now();
  const tick = (now) => { window.__f.push([now, now - last]); last = now; requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
});

if (!medir) await p.addInitScript((rotulo) => {
  addEventListener("DOMContentLoaded", () => {
    const tag = document.createElement("div");
    tag.textContent = rotulo;
    tag.style.cssText = "position:fixed;left:50%;bottom:10px;translate:-50% 0;z-index:99999;padding:6px 16px;border-radius:999px;background:#111;color:#fff;font:600 15px system-ui,sans-serif;pointer-events:none;opacity:.92";
    document.documentElement.append(tag);
  });
}, rotulo);
await p.route("**/api/profile/**", (r) => r.fulfill({ json: { about: null, aboutAt: null, blocked: false, group: null } }));
await p.route("**/api/state", async (r) => { const res = await r.fetch({ maxRetries: 2 }); const j = await res.json(); j.connection.status = "conectado"; await r.fulfill({ response: res, json: j }); });
await p.route(/\/api\/chats\/[^/]+\/messages$/, async (r) => {
  if (r.request().method() !== "GET") return r.fallback();
  const res = await r.fetch({ maxRetries: 2 });
  const list = await res.json();
  const jid = decodeURIComponent(r.request().url().match(/chats\/([^/]+)\/messages/)[1]);
  const foto = jid === fotoJid ? [{ ...message(jid, "IMG-PAISAGEM", "Foto da frente do hotel"), at: Date.now() - 60000, kind: "image", media: { type: "image", mimetype: "image/png", fileName: null, size: 9000, seconds: null, ptt: false, waveform: null, album: null } }] : [];
  await r.fulfill({ response: res, json: [...list, ...foto, ...sent.filter((m) => m.chatJid === jid)] });
});
await p.route(/\/api\/media\/[^/]+\/[^/?]+/, (r) => r.fulfill({ status: 200, contentType: "image/png", body: FOTO, headers: { "cache-control": "max-age=600" } }));
await p.route(/\/api\/chats\/[^/]+\/media\?/, (r) => r.fulfill({ json: [] }));
await p.route("**/send", async (r) => {
  const body = r.request().postDataJSON() ?? {};
  const jid = decodeURIComponent(r.request().url().match(/chats\/([^/]+)\//)[1]);
  const real = message(jid, `REAL-${Date.now()}`, body.text ?? "", true);
  real.ack = 1;
  sent.push(real);
  await new Promise((s) => setTimeout(s, 350));
  await p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:message", { detail: m })), real);
  const chats = await p.evaluate(() => fetch("/api/chats").then((x) => x.json()));
  await r.fulfill({ json: { ...chats.find((c) => c.jid === jid), lastText: real.text, lastAt: real.at, lastFromMe: true } });
  setTimeout(() => p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:update", { detail: m })), { ...real, ack: 2 }).catch(() => undefined), 500);
  setTimeout(() => p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:update", { detail: m })), { ...real, ack: 3 }).catch(() => undefined), 1100);
});

await p.goto(url);
await p.waitForSelector(".chat-item__name");
// Com que o navegador desenha: sem placa de vídeo aparece SwiftShader ou llvmpipe, e a medida do Vidro não vale.
const renderizador = await p.evaluate(() => {
  const gl = document.createElement("canvas").getContext("webgl");
  const info = gl?.getExtension("WEBGL_debug_renderer_info");
  return (info && gl.getParameter(info.UNMASKED_RENDERER_WEBGL)) || "desconhecido";
});
await p.waitForSelector(`html[data-style="${uiStyle}"]`, { state: "attached", timeout: 5000 });
const chats = await p.evaluate(() => fetch("/api/chats").then((x) => x.json()));
const jidOf = (name) => chats.find((c) => c.name.startsWith(name)).jid;
fotoJid = jidOf("Carlos");
const mariana = jidOf("Mariana");

// Cada passo começa num instante fixo desde a abertura: os vídeos de antes e depois ficam alinhados.
const log = [];
const passo = async (seg, nome, fn) => {
  const falta = t0 + seg * 1000 - Date.now();
  if (falta > 0) await p.waitForTimeout(falta);
  if (medir) await p.evaluate((n) => window.__m.push([n, performance.now()]), nome);
  try { await Promise.race([fn(), new Promise((_, no) => setTimeout(() => no(new Error("demorou")), 4000))]); log.push(`${seg}s ${nome}: ok (${((Date.now() - t0) / 1000).toFixed(1)}s)`); } catch (e) { log.push(`${seg}s ${nome}: FALHOU ${String(e).slice(0, 120)}`); }
};
const recebe = (jid, text) => { const m = message(jid, `IN-${seq}`, text); sent.push(m); return p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:message", { detail: m })), m); };
const campo = p.locator("textarea").first();
const bolha = () => p.locator(".message-row .bubble").last();
const copiar = async () => { await bolha().click({ button: "right" }); await p.getByRole("menuitem", { name: "Copiar", exact: true }).click(); };
const aba = (nome) => p.locator(".list-pane__status-tabs [role=tab]", { hasText: nome }).click();

await passo(3, "abrir conversa (Mariana)", () => p.locator(".chat-item", { hasText: "Mariana" }).first().click());
await passo(5, "receber mensagem", () => recebe(mariana, "Bom dia! O motorista já saiu?"));
await passo(6.2, "receber outra", () => recebe(mariana, "O voo adiantou 20 minutos."));
await passo(7.6, "digitar", () => campo.pressSequentially("Já saiu, chega em 10 minutos.", { delay: 22 }));
await passo(9, "enviar", () => p.keyboard.press("Enter"));
await passo(11.4, "aba Aguardando", () => aba("Aguardando"));
await passo(12.6, "aba Resolvidas", () => aba("Resolvidas"));
await passo(13.8, "aba Abertas", () => aba("Abertas"));
await passo(15.2, "menu da mensagem", () => bolha().click({ button: "right" }));
await passo(16.8, "fechar menu", () => p.keyboard.press("Escape"));
await passo(17.6, "aviso 1", copiar);
await passo(18.5, "aviso 2", copiar);
await passo(19.4, "aviso 3", copiar);
await passo(21.4, "abrir Configurações", () => p.getByLabel("Abrir configurações").click());
await passo(23.4, "fechar Configurações", () => p.keyboard.press("Escape"));
await passo(24.6, "abrir Nova conversa", () => p.locator('[aria-label="Nova conversa"]:is(button)').click());
await passo(26.4, "fechar Nova conversa", () => p.keyboard.press("Escape"));
await passo(27.6, "abrir conversa (Carlos)", () => p.locator(".chat-item", { hasText: "Carlos" }).first().click());
await passo(29.2, "abrir imagem", async () => {
  const foto = p.locator('img[data-media-id="IMG-PAISAGEM"]');
  await foto.evaluate((el) => (el.closest("button") ?? el).scrollIntoView({ block: "center", behavior: "instant" }));
  await p.waitForFunction(() => document.querySelector('img[data-media-id="IMG-PAISAGEM"]')?.naturalWidth > 0, null, { timeout: 2500 });
  await foto.click();
});
await passo(31.4, "fechar imagem", () => p.keyboard.press("Escape"));
await passo(32.8, "enviar ↔ microfone", () => campo.pressSequentially("Ok", { delay: 160 }));
await passo(34, "apagar", () => campo.fill(""));
await passo(35.4, "fim", async () => undefined);

let reprovou = log.some((l) => l.includes("FALHOU"));
if (medir) {
  const { f, m } = await p.evaluate(() => ({ f: window.__f, m: window.__m }));
  const p95 = (list) => { const o = [...list].sort((a, b) => a - b); return o.length ? Math.round(o[Math.min(o.length - 1, Math.floor(o.length * 0.95))]) : 0; };
  const resumo = (d) => ({ quadros: d.length, max: Math.round(Math.max(0, ...d)), p95: p95(d), longos: d.filter((x) => Math.round(x) > FRAME_MAX).length });
  // Janela de cada passo: do início dele até 1,2 s depois (cobre a animação mais longa, 836 ms).
  const marcas = m.filter(([n]) => n !== "fim");
  const passos = marcas.map(([nome, t]) => ({ nome, ...resumo(f.filter(([at]) => at >= t && at <= t + 1200).map(([, dt]) => dt)) }));
  const geral = resumo(f.filter(([at]) => marcas.some(([, t]) => at >= t && at <= t + 1200)).map(([, dt]) => dt));
  const fora = geral.max > FRAME_MAX || geral.p95 > FRAME_P95;
  const relatar = process.env.QUADROS === "relatar";
  if (fora && !relatar) reprovou = true;
  writeFileSync(`${out}/quadros.json`, JSON.stringify({ estilo: styleName, renderizador, geral, passos }, null, 1));
  const veredito = fora ? (relatar ? "fora do limite (só relatado)" : "fora do limite") : "dentro do limite";
  const linhas = [
    `### Fluidez · estilo ${styleName}: ${veredito}`,
    "",
    `Renderizador: ${renderizador}. Limite: nenhum quadro acima de ${FRAME_MAX} ms e p95 até ${FRAME_P95} ms.`,
    `No passeio inteiro: ${geral.quadros} quadros, o mais longo ${geral.max} ms, p95 ${geral.p95} ms, ${geral.longos} acima de ${FRAME_MAX} ms.`,
    "",
    "| Passo | Quadros | Mais longo | p95 | Acima de 50 ms |",
    "|---|---|---|---|---|",
    ...passos.map((x) => `| ${x.nome} | ${x.quadros} | ${x.max} ms | ${x.p95} ms | ${x.longos} |`),
  ];
  writeFileSync(`${out}/resumo.md`, linhas.join("\n") + "\n");
  console.log(linhas.slice(0, 4).join("\n"));
}
const video = medir ? null : p.video();
await ctx.close();
if (video) { await video.saveAs(`${out}/vitrine.webm`); await video.delete().catch(() => undefined); }
await browser.close();
await api("api/settings", { prefs: { uiStyle: original } });
writeFileSync(`${out}/passos.txt`, log.join("\n") + "\n");
for (const l of log) if (l.includes("FALHOU")) console.log(l);
process.exit(reprovou ? 1 : 0);
