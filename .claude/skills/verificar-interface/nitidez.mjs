// Nitidez de imagem grande mostrada pequena (ui/crisp-image.ts), sem WhatsApp: uma folha A4 fictícia
// (2382×3369, texto miúdo) como imagem enviada, em tela com escala de 125% (notebook Windows comum).
// Tira print da miniatura na conversa e da imagem ajustada no visualizador, mede o tamanho de layout e
// confere que a versão reduzida entrou sem mudar o tamanho, que o zoom volta ao original e que Esc fecha.
//
// Uso: build de produção, servidor no ar com `WA_DISABLED=1 pnpm serve` e o seed.ts;
//   PLAYWRIGHT_CORE=<pasta com node_modules/playwright-core> node nitidez.mjs <pasta-de-saída>
//   CHROMIUM=<executável>; INBOX_URL para outra porta; ESCALA=1.5 para outra escala de tela.
//   ANTES=1 desliga a redução (sem createImageBitmap, como antes da correção) para o print de comparação.
// Gera <saída>/{antes|depois}-miniatura.png, -visualizador.png, -medidas.json. Sai com 1 se algo falhar.
import { createRequire } from "node:module";
import { mkdirSync, writeFileSync } from "node:fs";

const require = createRequire(`${process.env.PLAYWRIGHT_CORE}/node_modules/`);
const { chromium } = require("playwright-core");
const out = process.argv[2];
if (!out) throw new Error("Informe a pasta de saída.");
mkdirSync(out, { recursive: true });
const url = process.env.INBOX_URL ?? "http://127.0.0.1:38291/";
const dpr = Number(process.env.ESCALA ?? 1.25);
const before = !!process.env.ANTES;
const tag = before ? "antes" : "depois";
const ID = "IMG-A4";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });
const ctx = await browser.newContext({ viewport: { width: 1280, height: 720 }, deviceScaleFactor: dpr, locale: "pt-BR", colorScheme: "light" });
const p = await ctx.newPage();
const errors = [];
p.on("console", (m) => { if (m.type() === "error" && !/api\/photo\//.test(m.location().url ?? "") && !/404/.test(m.text())) errors.push(m.text().slice(0, 200)); });
p.on("pageerror", (e) => errors.push(String(e).slice(0, 200)));
if (before) await p.addInitScript(() => { delete window.createImageBitmap; });

// Folha A4 fictícia, desenhada num canvas do próprio Chromium (sem dado real).
await p.goto("about:blank");
const a4 = Buffer.from(await p.evaluate(async () => {
  const c = new OffscreenCanvas(2382, 3369), g = c.getContext("2d");
  g.fillStyle = "#fff"; g.fillRect(0, 0, c.width, c.height); g.fillStyle = "#1a1a1a";
  g.font = "bold 64px sans-serif"; g.fillText("FICHA DO MOTORISTA (EXEMPLO FICTÍCIO)", 120, 200);
  g.font = "bold 44px sans-serif"; g.fillText("Nome: Fulano de Tal da Silva", 120, 330);
  g.font = "28px sans-serif";
  for (let i = 0; i < 88; i++) g.fillText(`Campo ${i + 1}: Fulano de Tal · CNH 00000000000 · Placa ABC1D23 · (11) 90000-0000`, 120, 440 + i * 32);
  return [...new Uint8Array(await (await c.convertToBlob({ type: "image/png" })).arrayBuffer())];
}));

await p.route("**/api/profile/**", (r) => r.fulfill({ json: { about: null, aboutAt: null, blocked: false, group: null } }));
await p.route("**/api/state", async (r) => { const res = await r.fetch(); const j = await res.json(); j.connection.status = "conectado"; await r.fulfill({ response: res, json: j }); });
await p.route(/\/api\/media\/[^/]+\/[^/?]+/, (r) => (r.request().url().includes(ID) ? r.fulfill({ status: 200, contentType: "image/png", body: a4, headers: { "cache-control": "max-age=600" } }) : r.fallback()));
let jid = "";
await p.route(/\/api\/chats\/[^/]+\/messages$/, async (r) => {
  if (r.request().method() !== "GET") return r.fallback();
  const res = await r.fetch();
  const list = await res.json();
  const chat = decodeURIComponent(r.request().url().match(/chats\/([^/]+)\/messages/)[1]);
  const img = { chatJid: chat, id: ID, fromMe: true, at: Date.now(), text: "", kind: "image", media: { type: "image", mimetype: "image/png", fileName: null, size: a4.length, seconds: null, ptt: false, waveform: null, album: null }, contacts: null, quoted: null, deleted: false, sender: null, ack: 3, editedAt: null, reactions: [], extra: null, poll: null, starred: false, forwarded: 0 };
  await r.fulfill({ response: res, json: chat === jid ? [...list, img] : list });
});
await p.route(/\/api\/chats\/[^/]+\/media\?/, (r) => r.fulfill({ json: [] }));

await p.goto(url);
await p.waitForSelector(".chat-item__name");
jid = (await p.evaluate(() => fetch("/api/chats").then((x) => x.json())))[0].jid;
await p.locator(".chat-item").first().click();
const thumb = p.locator(`img[data-media-id="${ID}"]`);
await thumb.waitFor();
await thumb.evaluate((i) => i.decode());
await p.locator(".messages").evaluate((el) => { el.scrollTop = el.scrollHeight; });
const measure = (sel) => p.evaluate((sel) => { const i = document.querySelector(sel); return { layout: [i.offsetWidth, i.offsetHeight], natural: [i.naturalWidth, i.naturalHeight], reduzida: i.currentSrc.startsWith("blob:"), srcset: i.getAttribute("srcset")?.replace(/blob:[^ ]+/, "blob:…") ?? null }; }, sel);
const before1 = await measure(`img[data-media-id="${ID}"]`);
await p.waitForFunction((id) => document.querySelector(`img[data-media-id="${id}"]`).currentSrc.startsWith("blob:"), ID, { timeout: 4000 }).catch(() => undefined);
await p.waitForTimeout(300);
const thumbM = await measure(`img[data-media-id="${ID}"]`);
await thumb.screenshot({ path: `${out}/${tag}-miniatura.png` });

await thumb.click();
const big = ".viewer-shell .zoomable__img";
await p.waitForSelector(big);
await p.waitForTimeout(900); // voo de abertura + versão reduzida
const fitM = await measure(big);
const box = await p.locator(big).boundingBox();
// Mesmo trecho (terço de cima da folha), em pixels de tela.
await p.screenshot({ path: `${out}/${tag}-visualizador.png`, clip: { x: box.x, y: box.y + box.height * 0.05, width: box.width, height: box.height * 0.3 } });
await p.keyboard.press("+");
await p.waitForTimeout(500);
const zoomM = await measure(big);
await p.keyboard.press("0");
await p.waitForTimeout(500);
const backM = await measure(big);
await p.keyboard.press("Escape");
await p.waitForTimeout(700);
const closed = (await p.locator(".viewer-shell").count()) === 0;

const checks = before
  ? []
  : [
      ["miniatura com a versão reduzida", thumbM.reduzida],
      ["miniatura no mesmo tamanho de layout", thumbM.layout.join() === before1.layout.join()],
      ["visualizador ajustado com a versão reduzida", fitM.reduzida],
      ["com zoom volta ao original", !zoomM.reduzida],
      ["zoom 0 volta à versão reduzida", backM.reduzida],
    ];
checks.push(["Esc fecha o visualizador", closed], ["console sem erros", errors.length === 0]);
const res = { escala: dpr, modo: tag, miniaturaAntesDaTroca: before1, miniatura: thumbM, visualizador: fitM, comZoom: zoomM, voltaAoAjuste: backM, erros: errors, conferencias: Object.fromEntries(checks) };
writeFileSync(`${out}/${tag}-medidas.json`, JSON.stringify(res, null, 2));
console.log(JSON.stringify(res, null, 2));
await browser.close();
const bad = checks.filter(([, ok]) => !ok);
if (bad.length) { console.log(`FALHOU: ${bad.map(([n]) => n).join("; ")}`); process.exit(1); }
console.log("Tudo certo.");
