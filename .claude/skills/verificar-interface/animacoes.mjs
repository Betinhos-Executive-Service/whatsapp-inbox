// Animações da interface, sem WhatsApp: finge "Conectado" só no navegador, simula os eventos do servidor
// (mensagem recebida, enviada, conversa que sobe na lista), grava vídeo e mede o tempo de cada quadro.
// Nada é enviado: o POST de envio é respondido aqui dentro.
//
// Uso: build de produção (`pnpm build`; o React de desenvolvimento é 3x mais lento e falseia a medida),
// servidor no ar com `WA_DISABLED=1 pnpm serve` e os dois seeds (seed.ts e seed-longo.ts);
//   PLAYWRIGHT_CORE=<pasta com node_modules/playwright-core> node animacoes.mjs <pasta-de-saída> [--so-medir]
//   CHROMIUM=<executável> para usar um Chromium já instalado; INBOX_URL para outra porta.
// Sai com código 1 se alguma conferência falhar (com --so-medir só relata: serve para gravar o "antes").
// SEM_VIDEO=1 não grava (a gravação pesa: para medir quadros com folga, rode também sem ela).
// QUADROS=relatar: o tempo de quadro é só relatado, sem reprovar (máquina do CI, sem placa de vídeo, não
// serve de régua de fluidez); as conferências de comportamento continuam valendo.
// PRINTS=1: no fim, congela cada movimento no meio e tira um print em <saída>/prints/ (animação não aparece
// em print comum; serve para o PR). Não confere nada: use junto com --so-medir.
// Gera <saída>/animacoes.webm, <saída>/reduzido.webm, <saída>/reduzido-app.webm, <saída>/animacoes.json
// e <saída>/resumo.md (tabela das cenas, para o resumo do job).
import { createRequire } from "node:module";
import { mkdirSync, writeFileSync } from "node:fs";
import { deflateSync } from "node:zlib";

const require = createRequire(`${process.env.PLAYWRIGHT_CORE}/node_modules/`);
const { chromium } = require("playwright-core");
const out = process.argv[2];
if (!out) throw new Error("Informe a pasta de saída.");
const measureOnly = process.argv.includes("--so-medir");
const url = process.env.INBOX_URL ?? "http://127.0.0.1:38291/";
mkdirSync(out, { recursive: true });

// Limites do cenário 11 da spec (docs/features/animacoes-fluidas/spec.md).
const FRAME_MAX = 50;
const FRAME_P95 = 20;
const framesStrict = process.env.QUADROS !== "relatar";

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });
const results = [];
let failed = 0;

function initScript() {
  // "Conectado" só na tela, e os ouvintes do SSE guardados para simular eventos do servidor.
  // O estado que chega pelo fluxo de eventos também diz "conectado" e, no modo "app", "Reduzir animações" ligado.
  const fix = (o) => { const c = o.connection ?? o; c.status = "conectado"; if (window.__appReduced && o.prefs) o.prefs.reduceMotion = true; return o; };
  const add = EventSource.prototype.addEventListener;
  window.__sse = {};
  EventSource.prototype.addEventListener = function (t, fn, ...r) {
    window.__sse[t] = (data) => fn({ data: JSON.stringify(data) });
    if (t === "state") return add.call(this, t, (e) => fn({ data: JSON.stringify(fix(JSON.parse(e.data))) }), ...r);
    if (t === "connection") return add.call(this, t, (e) => fn({ data: JSON.stringify(fix({ connection: JSON.parse(e.data) }).connection) }), ...r);
    return add.call(this, t, fn, ...r);
  };
  // Tempo entre quadros enquanto a cena roda.
  const frames = { on: false, last: 0, list: [], slow: [], mark: "" };
  // Quadros longos medidos pelo navegador, para dizer de onde veio um quadro lento (script, estilo ou pintura).
  const loaf = [];
  try {
    new PerformanceObserver((l) => {
      for (const e of l.getEntries()) loaf.push({ t: e.startTime, ms: Math.round(e.duration), bloqueio: Math.round(e.blockingDuration), ateRender: Math.round((e.renderStart || e.startTime) - e.startTime), estilo: Math.round(e.startTime + e.duration - (e.styleAndLayoutStart || e.startTime + e.duration)), scripts: e.scripts.map((x) => `${x.invoker || x.invokerType}${x.sourceFunctionName ? `:${x.sourceFunctionName}` : ""} ${Math.round(x.duration)} ms`).slice(0, 4) });
    }).observe({ type: "long-animation-frame", buffered: true });
  } catch { /* navegador sem essa medida */ }
  const tick = (t) => {
    if (frames.on) {
      if (frames.last) { frames.list.push(t - frames.last); if (t - frames.last > 40) frames.slow.push({ ms: Math.round(t - frames.last), de: frames.last, ate: t, etapa: frames.mark }); }
      frames.last = t;
    }
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  window.__framesStart = () => { frames.on = true; frames.last = 0; frames.list = []; frames.slow = []; frames.mark = ""; };
  // Nome da etapa em curso dentro da cena: aparece junto do quadro lento.
  window.__mark = (name) => { frames.mark = name; };
  window.__framesStop = () => {
    frames.on = false;
    const lentos = frames.slow.map((f) => ({ ms: f.ms, etapa: f.etapa, navegador: loaf.filter((e) => e.t < f.ate && e.t + e.ms > f.de).map(({ t, ...e }) => e) }));
    return { list: frames.list, lentos };
  };
  // Animações em curso, fora as que giram sem fim (spinner) e as zeradas por "Reduzir animações".
  window.__anims = (selector) => document.getAnimations().flatMap((a) => {
    const timing = a.effect?.getTiming?.() ?? {};
    const el = a.effect?.target;
    if (!el || timing.iterations === Infinity || !(Number(timing.duration) > 1) || a.playState !== "running") return [];
    if (selector && !el.closest(selector)) return [];
    const props = [...new Set((a.effect.getKeyframes?.() ?? []).flatMap((k) => Object.keys(k)))].filter((k) => !["offset", "easing", "composite", "computedOffset"].includes(k));
    return [{ css: typeof CSSAnimation !== "undefined" && a instanceof CSSAnimation, el: `${el.tagName.toLowerCase()}.${String(el.className).split(" ")[0]}`, nome: a.animationName ?? a.transitionProperty ?? "script", props, ms: Number(timing.duration) }];
  });
}

async function open(name, { reduced = false, appReduced = false } = {}) {
  const ctx = await browser.newContext({
    viewport: { width: 1280, height: 800 }, locale: "pt-BR", colorScheme: "light",
    reducedMotion: reduced ? "reduce" : "no-preference",
    ...(process.env.SEM_VIDEO ? {} : { recordVideo: { dir: out, size: { width: 1280, height: 800 } } }),
  });
  const p = await ctx.newPage();
  p.errors = [];
  p.on("console", (m) => { if (m.type() === "error" && !/api\/photo\//.test(m.location().url ?? "") && !/404/.test(m.text())) p.errors.push(m.text().slice(0, 200)); });
  p.on("response", (r) => { if (r.status() >= 500) p.errors.push(`${r.status()} ${r.url().slice(0, 120)}`); });
  p.on("pageerror", (e) => p.errors.push(String(e).slice(0, 200)));
  if (appReduced) await p.addInitScript(() => { window.__appReduced = true; });
  await p.addInitScript(initScript);
  // Sem WhatsApp (WA_DISABLED) o perfil responde 500; aqui ele vem vazio, como de um contato sem recado.
  await p.route("**/api/profile/**", (r) => r.fulfill({ json: { about: null, aboutAt: null, blocked: false, group: null } }));
  await p.route("**/api/state", async (r) => { const res = await r.fetch(); const j = await res.json(); j.connection.status = "conectado"; if (appReduced) j.prefs = { ...j.prefs, reduceMotion: true }; await r.fulfill({ response: res, json: j }); });
  // Mensagens "enviadas" nesta sessão: o servidor não as tem, então entram na releitura do fim da conversa.
  p.sent = [];
  await p.route(/\/api\/chats\/[^/]+\/messages$/, async (r) => {
    if (r.request().method() !== "GET") return r.fallback();
    const res = await r.fetch();
    const list = await res.json();
    const jid = decodeURIComponent(r.request().url().match(/chats\/([^/]+)\/messages/)[1]);
    await r.fulfill({ response: res, json: [...list, ...(p.media?.jid === jid ? p.media.list : []), ...p.sent.filter((m) => m.chatJid === jid)] });
  });
  // Mídia fictícia (o seed não tem): PNGs gerados aqui e a lista da galeria da conversa.
  await p.route(/\/api\/media\/[^/]+\/[^/?]+/, async (r) => {
    const id = decodeURIComponent(r.request().url().match(/\/api\/media\/[^/]+\/([^/?]+)/)[1]);
    const png = PNGS[id];
    if (!png) return r.fallback();
    await r.fulfill({ status: 200, contentType: "image/png", body: png, headers: { "cache-control": "max-age=600" } });
  });
  await p.route(/\/api\/chats\/[^/]+\/media\?/, async (r) => {
    const jid = decodeURIComponent(r.request().url().match(/chats\/([^/]+)\/media/)[1]);
    if (p.media?.jid !== jid || /before=/.test(r.request().url())) return r.fulfill({ json: [] });
    // Rede de verdade: a lista (e a tira de miniaturas, que encolhe o palco) chega no meio do voo.
    await new Promise((ok) => setTimeout(ok, 150));
    await r.fulfill({ json: p.media.list.filter((m) => m.media).reverse() });
  });
  await p.route("**/send", async (r) => {
    const body = r.request().postDataJSON() ?? {};
    const jid = decodeURIComponent(r.request().url().match(/chats\/([^/]+)\//)[1]);
    const real = message(jid, `REAL-${Date.now()}`, body.text ?? "", true);
    real.ack = 1;
    p.sent.push(real);
    await new Promise((s) => setTimeout(s, 350));
    await p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:message", { detail: m })), real);
    const chats = await p.evaluate(() => fetch("/api/chats").then((x) => x.json()));
    await r.fulfill({ json: { ...chats.find((c) => c.jid === jid), lastText: real.text, lastAt: real.at, lastFromMe: true } });
    // O WhatsApp confirma a entrega e a leitura um pouco depois.
    setTimeout(() => p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:update", { detail: m })), { ...real, ack: 2 }).catch(() => undefined), 500);
    setTimeout(() => p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:update", { detail: m })), { ...real, ack: 3 }).catch(() => undefined), 1100);
  });
  await p.goto(url);
  await p.waitForSelector(".chat-item__name");
  await p.waitForTimeout(600);
  p.videoName = name;
  return p;
}

async function close(p) {
  const video = p.video();
  await p.context().close();
  await video?.saveAs(`${out}/${p.videoName}.webm`);
  await video?.delete().catch(() => undefined);
}

// PNG de duas faixas (para ver distorção): metade de cima `a`, metade de baixo `b`.
function png(w, h, a, b) {
  const crcTable = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
  const crc = (buf) => { let c = 0xffffffff; for (const x of buf) c = crcTable[(c ^ x) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
  const chunk = (type, data) => { const len = Buffer.alloc(4); len.writeUInt32BE(data.length); const td = Buffer.concat([Buffer.from(type), data]); const c = Buffer.alloc(4); c.writeUInt32BE(crc(td)); return Buffer.concat([len, td, c]); };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(w, 0); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2;
  const raw = Buffer.alloc((w * 3 + 1) * h);
  for (let y = 0; y < h; y++) { const c = y < h / 2 ? a : b; const o = y * (w * 3 + 1); for (let x = 0; x < w; x++) raw.set(c, o + 1 + x * 3); }
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}
const PNGS = {
  "IMG-PAISAGEM": png(1200, 800, [30, 120, 200], [240, 170, 40]),
  "IMG-RETRATO": png(800, 1200, [40, 160, 90], [200, 60, 80]),
  "IMG-ALBUM-1": png(1200, 800, [120, 60, 180], [250, 230, 200]),
  "IMG-ALBUM-2": png(800, 1200, [20, 20, 20], [90, 200, 220]),
};
const SIZE = { "IMG-PAISAGEM": [1200, 800], "IMG-RETRATO": [800, 1200], "IMG-ALBUM-1": [1200, 800], "IMG-ALBUM-2": [800, 1200] };

let seq = 0;
function message(chatJid, id, text, fromMe = false) {
  return { chatJid, id, fromMe, at: Date.now() + seq++, text, kind: "text", media: null, contacts: null, quoted: null, deleted: false, sender: null, ack: fromMe ? 0 : null, editedAt: null, reactions: [], extra: null, poll: null, starred: false, forwarded: 0 };
}

async function openChat(p, name) {
  const rq = p.waitForRequest((r) => /\/messages/.test(r.url()));
  await p.locator(".chat-item", { hasText: name }).first().click();
  const jid = decodeURIComponent((await rq).url().match(/chats\/([^/]+)\/messages/)[1]);
  await p.waitForSelector(".message-row");
  return jid;
}

// Conversa `name` com uma foto paisagem, uma retrato e um álbum de duas fotos, mais um texto no fim.
async function openWithMedia(p, name) {
  const chats = await p.evaluate(() => fetch("/api/chats").then((x) => x.json()));
  const jid = chats.find((c) => c.name.startsWith(name)).jid;
  const img = (id, text, album = null) => ({ ...message(jid, id, text), kind: "image", media: { type: "image", mimetype: "image/png", fileName: null, size: 9000, seconds: null, ptt: false, waveform: null, album } });
  p.media = { jid, list: [img("IMG-PAISAGEM", "Foto da frente do hotel"), img("IMG-RETRATO", "Placa do carro"), img("IMG-ALBUM-1", "", "ALB-1"), img("IMG-ALBUM-2", "", "ALB-1"), message(jid, `TXT-${seq}`, "Seguem as fotos.")] };
  await openChat(p, name);
  await p.waitForSelector('img[data-media-id="IMG-ALBUM-2"]');
  await p.evaluate(() => Promise.all([...document.querySelectorAll("img[data-media-id]")].map((i) => i.decode().catch(() => undefined))));
  await p.locator(".messages").evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await p.waitForTimeout(400);
  return jid;
}

// Abre a mídia `id` clicando na miniatura e grava, quadro a quadro, o retângulo da imagem grande e o recorte.
const openViewer = (p, id) => p.evaluate((id) => new Promise((done) => {
  const thumb = document.querySelector(`img[data-media-id="${id}"]`);
  thumb.scrollIntoView({ block: "center", behavior: "instant" });
  const t = thumb.getBoundingClientRect();
  const frames = [];
  const t0 = performance.now();
  // Como o clique do mouse: o botão recebe o foco e depois o clique.
  const btn = thumb.closest("button") ?? thumb;
  btn.focus();
  btn.click();
  const step = () => {
    const box = document.querySelector(".viewer-shell .zoomable");
    const img = box?.querySelector("img");
    if (img && getComputedStyle(img).visibility === "visible" && img.getBoundingClientRect().width) {
      const r = img.getBoundingClientRect();
      const a = box.getAnimations()[0];
      frames.push({ t: performance.now() - t0, x: r.x, y: r.y, w: r.width, h: r.height, anim: !!a && a.playState === "running", props: a ? Object.keys(a.effect.getKeyframes()[0]).filter((k) => !["offset", "easing", "composite", "computedOffset"].includes(k)) : [], clip: getComputedStyle(box).clipPath, tf: getComputedStyle(box).transform });
    }
    if (performance.now() - t0 < 600) requestAnimationFrame(later);
    else done({ thumb: { x: t.x, y: t.y, w: t.width, h: t.height }, frames });
  };
  // Mede depois da pintura do quadro (o ResizeObserver do visualizador corrige o voo entre o rAF e a pintura).
  const later = () => setTimeout(step, 0);
  requestAnimationFrame(later);
}), id);

// Fecha com Esc e grava os quadros até o visualizador sair do DOM; `extra` repete Esc e clique no meio da saída.
async function closeViewer(p, extra = false) {
  await p.evaluate(() => {
    const frames = [];
    const t0 = performance.now();
    window.__closing = new Promise((done) => {
      const step = () => {
        const box = document.querySelector(".viewer-shell .zoomable");
        const img = box?.querySelector("img");
        if (!document.querySelector(".viewer-shell")) return done({ gone: performance.now() - t0, frames });
        if (img) { const r = img.getBoundingClientRect(); frames.push({ t: performance.now() - t0, x: r.x, y: r.y, w: r.width, h: r.height }); }
        if (performance.now() - t0 > 1500) return done({ gone: null, frames });
        requestAnimationFrame(step);
      };
      requestAnimationFrame(step);
    });
  });
  await p.keyboard.press("Escape");
  if (extra) {
    await p.waitForTimeout(60);
    await p.keyboard.press("Escape");
    await p.evaluate(() => document.querySelector(".viewer-shell__close")?.click());
  }
  return p.evaluate(() => window.__closing);
}

const near = (a, b, tol) => Math.abs(a.x - b.x) <= tol && Math.abs(a.y - b.y) <= tol && Math.abs(a.w - b.w) <= tol && Math.abs(a.h - b.h) <= tol;

const receive = (p, jid, text) => p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:message", { detail: m })), message(jid, `IN-${seq}`, text));
const anims = (p, selector) => p.evaluate((s) => window.__anims(s), selector ?? null);
const atBottom = (p) => p.evaluate(() => { const el = document.querySelector(".messages"); return el.scrollHeight - el.scrollTop - el.clientHeight < 2; });

// `info: true`: os quadros são só relatados (montar uma conversa longa custa um quadro maior e não é animação).
async function scene(p, name, fn, { info = false } = {}) {
  const checks = [];
  const check = (ok, text, extra) => { checks.push({ ok: !!ok, text, ...(extra === undefined ? {} : { extra }) }); if (!ok) failed++; };
  await p.evaluate(() => window.__framesStart());
  let error = null;
  try { await fn(check); } catch (e) { error = String(e).slice(0, 300); failed++; }
  await p.waitForTimeout(60); // o navegador entrega a medida de quadro longo um instante depois
  const sample = await p.evaluate(() => window.__framesStop());
  const frames = sample.list.sort((a, b) => a - b);
  const stat = { n: frames.length, max: Math.round(frames.at(-1) ?? 0), p95: Math.round(frames[Math.floor(frames.length * 0.95)] ?? 0), ...(sample.lentos.length ? { lentos: sample.lentos } : {}) };
  if (!p.reduced && !info && framesStrict) {
    check(stat.max <= FRAME_MAX, `nenhum quadro acima de ${FRAME_MAX} ms`, stat.max);
    check(stat.p95 <= FRAME_P95, `95% dos quadros em até ${FRAME_P95} ms`, stat.p95);
  }
  results.push({ cena: name, quadros: stat, ...(error ? { erro: error } : {}), conferencias: checks });
  const bad = checks.filter((c) => !c.ok);
  console.log(`${error || bad.length ? "FALHOU" : "ok    "} ${name} · quadros ${stat.n}, máx ${stat.max} ms, p95 ${stat.p95} ms${error ? ` · ${error}` : ""}${bad.length ? ` · ${bad.map((c) => `${c.text}${c.extra === undefined ? "" : ` (${JSON.stringify(c.extra)})`}`).join("; ")}` : ""}`);
  for (const f of sample.lentos) console.log(`         quadro de ${f.ms} ms${f.etapa ? ` em "${f.etapa}"` : ""}${f.navegador.length ? ` · ${JSON.stringify(f.navegador)}` : " · sem quadro longo no navegador (espera de pintura, não de script)"}`);
}

// ---------- saídas animadas (cenário 8) ----------
// Liga, dentro da página, o acompanhamento da saída do elemento `sel` (quadro a quadro): se ficou no DOM com
// `data-closing`, quais propriedades animaram e quanto tempo levou para sair. Chame antes da tecla ou do clique.
const watchExit = (p, sel) => p.evaluate((sel) => {
  window.__exit = new Promise((done) => {
    const t0 = performance.now();
    const seen = { closing: false, props: new Set(), anims: 0, hit: null, focus: null };
    const step = () => {
      const el = document.querySelector(sel);
      const t = performance.now() - t0;
      if (!el) return done({ gone: t, closing: seen.closing, anims: seen.anims, props: [...seen.props], hit: seen.hit, focus: seen.focus });
      // Onde está o foco durante a saída (vale o último quadro antes de sair do DOM).
      if (seen.closing) { const a = document.activeElement; seen.focus = { solto: !a || a === document.body, dentro: !!a && el.contains(a), tag: a?.tagName?.toLowerCase() }; }
      if (el.matches("[data-closing]") || el.closest("[data-closing]") || el.querySelector("[data-closing]")) seen.closing = true;
      for (const a of window.__anims(sel)) { if (!a.css) continue; seen.anims++; a.props.forEach((k) => seen.props.add(k)); }
      // Quem está embaixo do centro do painel que sai: o painel não pode receber o clique.
      if (seen.closing && !seen.hit) {
        const r = el.getBoundingClientRect();
        const top = document.elementFromPoint(Math.min(innerWidth - 2, r.x + r.width / 2), Math.min(innerHeight - 2, r.y + r.height / 2));
        seen.hit = { dentro: !!top && el.contains(top), tag: top?.tagName?.toLowerCase() };
      }
      if (t > 1500) return done({ gone: null, closing: seen.closing, anims: seen.anims, props: [...seen.props], hit: seen.hit, focus: seen.focus });
      requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  });
}, sel);
const exitResult = (p) => p.evaluate(() => window.__exit);
const ALLOWED = ["transform", "opacity", "clipPath"];

// Fecha `sel` com `how` (função que dispara o fechamento) e confere o que o cenário 8 pede.
// `below` confere que um segundo Esc não fechou o que está por baixo; `focus` que o foco voltou ao botão.
async function exitChecks(p, check, nome, sel, how, { below, focus } = {}) {
  await p.evaluate((n) => window.__mark(`sair: ${n}`), nome);
  await watchExit(p, sel);
  await how();
  // Durante a saída: mais um Esc.
  await p.waitForTimeout(50);
  await p.keyboard.press("Escape");
  const r = await exitResult(p);
  check(r.closing, `${nome}: continua no DOM com data-closing durante a saída`, r);
  check(r.anims > 0 && (r.props.includes("opacity") || r.props.includes("transform")), `${nome}: animação de opacity/transform em curso`, r);
  check(r.props.every((k) => ALLOWED.includes(k)), `${nome}: só transform, opacity e clip-path`, r.props);
  check(r.gone !== null && r.gone <= 300 && r.gone >= 100, `${nome}: sai do DOM em até 300 ms (e não some de uma vez)`, r.gone);
  check(r.hit && !r.hit.dentro, `${nome}: o clique no meio do painel não o alcança durante a saída`, r.hit);
  if (below) check(await below(), `${nome}: Esc repetido não fechou o que está por baixo`);
  if (focus) {
    check(r.focus && !r.focus.solto && !r.focus.dentro, `${nome}: o foco já tinha voltado durante a saída (teclado não fica sem dono)`, r.focus);
    await p.waitForTimeout(80);
    check(await focus(), `${nome}: o foco voltou para o botão que abriu`);
  }
  return r;
}
const chatOpen = (p) => async () => (await p.locator(".message-row").count()) > 0 && (await p.locator(".chat-pane").count()) > 0;
const settle = async (p, ms = 450) => { await p.waitForTimeout(ms); await p.evaluate(() => window.__framesStart()); };
const focusIs = (p, selector) => async () => p.evaluate((s) => document.activeElement === document.querySelector(s), selector);
const swallowToast = (p) => p.evaluate(() => document.querySelectorAll(".toast").forEach((t) => t.querySelector("button[aria-label='Fechar aviso']")?.click()));
const exitScene = (nome, fn) => scene(p, `8 saídas animadas · ${nome}`, fn);

// ---------- conversa e lista, com animações ligadas ----------
let p = await open("animacoes");
let jid = await openChat(p, "Mariana");
await p.waitForTimeout(700);

await scene(p, "2 receber no fim", async (check) => {
  await receive(p, jid, "Perfeito, pode confirmar o carro para as 07:30.");
  await p.waitForTimeout(80);
  const a = await anims(p, ".messages");
  check(a.some((x) => /bubble|message-row/.test(x.el)), "o balão novo entra animado", a);
  check(a.every((x) => x.props.every((k) => ["transform", "opacity", "clipPath"].includes(k))), "só transform, opacity e clip-path", a);
  await p.waitForTimeout(700);
  check(await atBottom(p), "a conversa termina rolada no fim");
  check((await anims(p, ".messages")).length === 0, "nenhuma animação sobrando");
});

await scene(p, "1 enviar", async (check) => {
  await p.locator("textarea").first().fill("Confirmado! Motorista e placa seguem até as 18h.");
  await p.keyboard.press("Enter");
  await p.waitForTimeout(80);
  const a = await anims(p, ".messages");
  check(a.some((x) => /bubble|message-row/.test(x.el)), "o balão enviado entra animado", a);
  await p.waitForTimeout(500);
  // A confirmação troca o balão provisório pelo real: não pode animar de novo.
  check(!(await anims(p, ".messages")).some((x) => /^div\.(bubble|message-row|bubble-wrap|message-line)$/.test(x.el) && x.ms >= 200), "a confirmação do envio não repete a entrada");
  await p.waitForTimeout(1500);
  check(await atBottom(p), "a conversa termina rolada no fim");
  check((await p.locator(".bubble", { hasText: "Motorista e placa" }).count()) === 1, "um balão só, sem duplicar");
});

await scene(p, "6 rajada de 10 mensagens em 1 s", async (check) => {
  for (let i = 1; i <= 10; i++) { await receive(p, jid, `Mensagem em sequência ${i}`); await p.waitForTimeout(100); }
  await p.waitForTimeout(700);
  check(await atBottom(p), "a conversa termina rolada no fim");
  check((await anims(p, ".messages")).length === 0, "nenhuma animação sobrando");
  check((await p.locator(".bubble", { hasText: "Mensagem em sequência" }).count()) === 10, "as 10 mensagens na tela");
});

await scene(p, "3 receber com a conversa rolada para cima", async (check) => {
  await p.locator(".messages").evaluate((el) => { el.scrollTop = el.scrollHeight - el.clientHeight - 1200; });
  await p.waitForTimeout(300);
  const before = await p.locator(".messages").evaluate((el) => el.scrollTop);
  await receive(p, jid, "Só mais uma coisa: ele prefere água sem gás.");
  await p.waitForTimeout(80);
  check(!(await anims(p, ".messages")).some((x) => /^div\.(bubble|message-row|bubble-wrap|message-line)$/.test(x.el)), "nenhum balão anima fora da vista", await anims(p, ".messages"));
  await p.waitForTimeout(500);
  check((await p.locator(".messages").evaluate((el) => el.scrollTop)) === before, "a posição de leitura não se move");
  check((await p.locator(".jump-end .count").textContent().catch(() => "")).trim() === "1", "o botão de ir ao fim mostra 1 nova");
  await p.locator(".jump-end").click();
  await p.waitForTimeout(700);
});

await scene(p, "4 abrir outra conversa", async (check) => {
  await openChat(p, "Carlos");
  await p.waitForTimeout(60);
  const a = await anims(p, ".messages");
  check(!a.some((x) => /^div\.(bubble|bubble-wrap|message-line)$/.test(x.el)), "nenhuma entrada por balão ao abrir", a);
  await p.waitForTimeout(600);
});

await scene(p, "4b reabrir a conversa longa (quadros só relatados)", async (check) => {
  jid = await openChat(p, "Mariana");
  await p.waitForTimeout(60);
  const a = await anims(p, ".messages");
  check(!a.some((x) => /^div\.(bubble|bubble-wrap|message-line)$/.test(x.el)), "nenhuma entrada por balão ao abrir", a);
  await p.waitForTimeout(700);
  check(await atBottom(p), "a conversa abre rolada no fim");
}, { info: true });

await scene(p, "5 mensagem em outra conversa", async (check) => {
  const chats = await p.evaluate(() => fetch("/api/chats").then((x) => x.json()));
  const names = () => p.locator(".chat-list .chat-item__name").evaluateAll((els) => els.map((e) => e.textContent));
  const before = await names();
  const target = chats.find((c) => c.name === before[4]) ?? chats.find((c) => c.name === before.at(-1));
  const m = message(target.jid, `LIST-${seq}`, "Bom dia, tudo certo para amanhã?");
  await p.evaluate(({ m, chat }) => window.__sse.message({ message: m, chat }), { m, chat: { ...target, lastAt: m.at, lastText: m.text, lastFromMe: false, unread: (target.unread ?? 0) + 1 } });
  await p.waitForTimeout(80);
  const after = await names();
  check(after.indexOf(target.name) < before.indexOf(target.name), "a conversa subiu na lista", { de: before.indexOf(target.name), para: after.indexOf(target.name) });
  // Só as linhas `li.chat-row` (as transições de hover de background-color e opacity em app.css são antigas e legítimas).
  const rowAnims = async () => (await anims(p, ".chat-list")).filter((x) => x.el.startsWith("li.chat-row"));
  const a = await rowAnims();
  check(a.some((x) => x.props.includes("transform")), "as linhas deslizam até o lugar novo", a);
  check(a.every((x) => x.props.every((k) => ["transform", "opacity", "clipPath"].includes(k))), "só transform, opacity e clip-path", a);
  const count = (await anims(p, ".chat-list")).filter((x) => x.el.startsWith("span.count"));
  check(count.some((x) => x.props.includes("transform") && x.ms >= 400), "o contador de não lidas quica ao mudar", count);
  await p.waitForTimeout(800);
  check((await rowAnims()).length === 0, "nenhuma animação sobrando");
});

await scene(p, "5b trocar de aba e buscar não anima a lista", async (check) => {
  const rowAnims = async () => (await anims(p, ".chat-list")).filter((x) => x.el.startsWith("li.chat-row"));
  const seen = [];
  const watch = async () => { for (let i = 0; i < 6; i++) { seen.push(...(await rowAnims())); await p.waitForTimeout(40); } };
  await p.locator("[role=tab]").nth(1).click();
  await watch();
  await p.locator("[role=tab]").nth(0).click();
  await watch();
  await p.getByLabel("Buscar conversa").fill("Ma");
  await watch();
  await p.getByLabel("Buscar conversa").fill("");
  await watch();
  check(seen.length === 0, "nenhuma linha anima ao trocar de aba ou buscar", seen.slice(0, 5));
});

// Abrir a conversa fica fora da medida (é a cena 4): aqui os quadros são só do visualizador.
await openWithMedia(p, "Carlos");
await scene(p, "7 abrir e fechar imagem", async (check) => {
  await p.evaluate(() => window.__mark("abrir a imagem"));
  const seen = [];
  const watch = async () => { for (let i = 0; i < 6; i++) { seen.push(...(await anims(p, ".viewer-shell"))); await p.waitForTimeout(40); } };
  // Paisagem: cresce da miniatura.
  const o = await openViewer(p, "IMG-PAISAGEM");
  const first = o.frames[0];
  check(first?.anim && first.props.includes("transform"), "logo após o clique a imagem grande anima transform", first);
  check(first && near(first, o.thumb, 4), "o primeiro quadro coincide com a miniatura (4 px)", { primeiro: first, miniatura: o.thumb });
  const last = o.frames.at(-1);
  const rest = await p.evaluate(() => { const b = document.querySelector(".viewer-shell .zoomable"); return { tf: getComputedStyle(b).transform, clip: getComputedStyle(b).clipPath, anims: b.getAnimations().length }; });
  check(!last.anim && rest.tf === "none" && rest.clip === "none" && rest.anims === 0, "no fim, imagem em repouso sem transform nem recorte sobrando", rest);
  const ratio = SIZE["IMG-PAISAGEM"][0] / SIZE["IMG-PAISAGEM"][1];
  check(o.frames.every((f) => Math.abs(f.w / f.h / ratio - 1) <= 0.02), "proporção constante no voo (2%)");
  await watch();
  await p.evaluate(() => window.__mark("fechar a imagem"));
  const c = await closeViewer(p, true);
  check(c.frames.length > 3, "ao fechar, a imagem anima de volta", c.frames.length);
  check(c.frames.length && near(c.frames.at(-1), o.thumb, 8), "o último quadro coincide com a miniatura (8 px)", { ultimo: c.frames.at(-1), miniatura: o.thumb });
  check(c.gone !== null && c.gone <= 400, "o visualizador sai do DOM em até 400 ms", c.gone);
  await p.waitForTimeout(300);
  check((await p.locator(".viewer-shell").count()) === 0 && (await p.locator(".message-row").count()) > 0, "Esc e clique repetidos na saída não quebram nada (conversa aberta)");
  check(await p.evaluate(() => !!document.activeElement?.querySelector?.('img[data-media-id="IMG-PAISAGEM"]')), "o foco volta para a miniatura");
  // Álbum: miniatura recortada (cover), voo com clip-path e sem distorcer.
  await p.evaluate(() => window.__mark("abrir a imagem do álbum"));
  const a = await openViewer(p, "IMG-ALBUM-2");
  check(a.frames[0]?.props.includes("clipPath"), "álbum: o voo usa clip-path", a.frames[0]);
  const ar = SIZE["IMG-ALBUM-2"][0] / SIZE["IMG-ALBUM-2"][1];
  check(a.frames.length > 5 && a.frames.every((f) => Math.abs(f.w / f.h / ar - 1) <= 0.02), "álbum: proporção constante no voo (2%)", a.frames.map((f) => +(f.w / f.h).toFixed(3)).slice(0, 8));
  await watch();
  await p.evaluate(() => window.__mark("fechar a imagem do álbum"));
  const ca = await closeViewer(p);
  check(ca.gone !== null && ca.gone <= 400, "álbum: fecha em até 400 ms", ca.gone);
  check(seen.every((x) => x.props.every((k) => ["transform", "opacity", "clipPath"].includes(k))), "só transform, opacity e clip-path", [...new Set(seen.map((x) => `${x.el}:${x.props}`))]);
  check(await p.evaluate(() => [...document.querySelectorAll("img[data-media-id]")].every((i) => getComputedStyle(i).visibility !== "hidden" && getComputedStyle(i).opacity === "1")), "nenhuma miniatura presa invisível");
});

// Cenário 8: modais, painéis, menus, seletor de emoji e avisos saem animados, sem clique nem tecla durante a saída.
await p.locator(".chat-item", { hasText: "Carlos" }).first().click();
await p.waitForSelector(".message-row");
await p.waitForTimeout(500);
const chatStill = chatOpen(p);

await exitScene("Configurações", async (check) => {
  const open = () => p.getByLabel("Abrir configurações").click();
  await open();
  await p.waitForSelector(".drawer__panel--settings");
  await settle(p);
  await exitChecks(p, check, "Configurações (Esc)", ".drawer", () => p.keyboard.press("Escape"), { below: chatStill, focus: focusIs(p, '[aria-label="Abrir configurações"]') });
  await open();
  await p.waitForSelector(".drawer__panel--settings");
  await p.waitForTimeout(350);
  await exitChecks(p, check, "Configurações (X)", ".drawer", () => p.getByLabel("Fechar configurações").click(), { below: chatStill });
  await open();
  await p.waitForSelector(".drawer__panel--settings");
  await p.waitForTimeout(350);
  await exitChecks(p, check, "Configurações (clique fora)", ".drawer", () => p.locator(".drawer__overlay").click({ position: { x: 8, y: 8 } }), { below: chatStill });
  // Reabrir durante a saída.
  await open();
  await p.waitForSelector(".drawer__panel--settings");
  await p.waitForTimeout(350);
  await p.keyboard.press("Escape");
  await p.waitForTimeout(70);
  await p.evaluate(() => document.querySelector('[aria-label="Abrir configurações"]').click());
  await p.waitForTimeout(500);
  check((await p.locator(".drawer").count()) === 1 && (await p.locator(".drawer[data-closing]").count()) === 0, "Configurações: reabrir durante a saída deixa um painel só, aberto");
  await p.keyboard.press("Escape");
  await p.waitForTimeout(400);
  check((await p.locator(".drawer").count()) === 0, "Configurações: fecha de novo depois de reaberta");
  check(await p.evaluate(() => document.querySelectorAll("[data-closing], [inert]").length === 0), "nada preso com data-closing ou inert");
});

await exitScene("Notas", async (check) => {
  const toggle = () => p.locator(".chat-pane__notes-toggle");
  await toggle().click();
  await p.waitForSelector(".notes");
  await settle(p);
  await exitChecks(p, check, "Notas (X)", ".notes", () => p.getByLabel("Fechar notas e lembretes").click(), { below: chatStill, focus: focusIs(p, '[title="Notas e lembretes"]') });
  await toggle().click();
  await p.waitForSelector(".notes");
  await p.waitForTimeout(350);
  // Reabrir durante a saída (o botão de notas na barra da conversa).
  await p.getByLabel("Fechar notas e lembretes").click();
  await p.waitForTimeout(70);
  await p.evaluate(() => document.querySelector(".chat-pane__notes-toggle").click());
  await p.waitForTimeout(450);
  check((await p.locator(".notes").count()) === 1 && (await p.locator(".notes[data-closing]").count()) === 0, "Notas: reabrir durante a saída deixa um painel só, aberto");
  await p.evaluate(() => document.querySelector(".chat-pane__notes-toggle").click());
  await p.waitForTimeout(400);
  check((await p.locator(".notes").count()) === 0, "Notas: fecha pelo botão da barra");
});

await exitScene("Perfil do contato", async (check) => {
  await p.locator(".chat-pane__who").click();
  await p.waitForSelector(".profile");
  await settle(p);
  await exitChecks(p, check, "Perfil (X)", ".profile", () => p.getByLabel("Fechar perfil").click(), { below: chatStill });
  // Trocar de Perfil para Notas não deixa os dois na tela.
  await p.locator(".chat-pane__who").click();
  await p.waitForSelector(".profile");
  await p.waitForTimeout(350);
  await p.locator(".chat-pane__notes-toggle").click();
  await p.waitForTimeout(60);
  check((await p.locator(".notes").count()) === 1, "Perfil para Notas: um painel lateral só, sem sobrepor", await p.locator(".notes").count());
  await p.locator(".chat-pane__notes-toggle").click();
  await p.waitForTimeout(400);
});

await exitScene("Modal (favoritas)", async (check) => {
  const open = () => p.getByLabel("Mensagens favoritas").click();
  await open();
  await p.waitForSelector(".modal");
  await settle(p);
  await exitChecks(p, check, "Modal (Esc)", ".modal", () => p.keyboard.press("Escape"), { below: chatStill, focus: focusIs(p, '[aria-label="Mensagens favoritas"]') });
  await open();
  await p.waitForSelector(".modal");
  await p.waitForTimeout(350);
  await exitChecks(p, check, "Modal (X)", ".modal", () => p.locator(".modal").getByLabel("Fechar").first().click());
  // Fechou e já clicou no campo de texto: o foco fica no campo, a janela que saiu não o puxa de volta.
  await open();
  await p.waitForSelector(".modal");
  await p.waitForTimeout(350);
  await p.keyboard.press("Escape");
  await p.locator(".composer textarea").click();
  await p.waitForTimeout(400);
  check(await p.evaluate(() => document.activeElement?.tagName === "TEXTAREA"), "Modal: clicar no campo de texto durante a saída mantém o foco no campo");
  await open();
  await p.waitForSelector(".modal");
  await p.waitForTimeout(350);
  await exitChecks(p, check, "Modal (clique fora)", ".modal", () => p.locator(".modal__overlay").click({ position: { x: 8, y: 8 } }));
  await open();
  await p.waitForSelector(".modal");
  await p.waitForTimeout(350);
  await p.keyboard.press("Escape");
  await p.waitForTimeout(70);
  await p.evaluate(() => document.querySelector('[aria-label="Mensagens favoritas"]').click());
  await p.waitForTimeout(500);
  check((await p.locator(".modal").count()) === 1 && (await p.locator(".modal[data-closing]").count()) === 0, "Modal: reabrir durante a saída deixa um só, aberto");
  await p.keyboard.press("Escape");
  await p.waitForTimeout(400);
  check((await p.locator(".modal").count()) === 0, "Modal: fecha de novo depois de reaberto");
});

await exitScene("Menu da conversa (lista)", async (check) => {
  const item = () => p.locator(".chat-item").nth(2);
  await item().click({ button: "right" });
  await p.waitForSelector(".ctx-menu--chat");
  await settle(p, 300);
  await exitChecks(p, check, "Menu da conversa (Esc)", ".ctx-menu--chat", () => p.keyboard.press("Escape"), { below: chatStill });
  await item().click({ button: "right" });
  await p.waitForSelector(".ctx-menu--chat");
  await p.waitForTimeout(300);
  await exitChecks(p, check, "Menu da conversa (clique fora)", ".ctx-menu--chat", () => p.mouse.click(700, 700));
  await item().click({ button: "right" });
  await p.waitForSelector(".ctx-menu--chat");
  await p.waitForTimeout(300);
  await p.keyboard.press("Escape");
  await p.waitForTimeout(70);
  await p.locator(".chat-item").nth(3).click({ button: "right" });
  await p.waitForTimeout(500);
  check((await p.locator(".ctx-menu--chat").count()) === 1 && (await p.locator(".ctx-menu--chat[data-closing]").count()) === 0, "Menu da conversa: abrir outro durante a saída deixa um menu só, aberto");
  await p.keyboard.press("Escape");
  await p.waitForTimeout(400);
});

await exitScene("Menu da mensagem e aviso", async (check) => {
  const bubble = () => p.locator(".bubble").last();
  await bubble().click({ button: "right" });
  await p.waitForSelector('[aria-label="Opções da mensagem"]');
  await settle(p, 300);
  await exitChecks(p, check, "Menu da mensagem (Esc)", '[aria-label="Opções da mensagem"]', () => p.keyboard.press("Escape"), { below: chatStill });
  await bubble().click({ button: "right" });
  await p.waitForSelector('[aria-label="Opções da mensagem"]');
  await p.waitForTimeout(300);
  await exitChecks(p, check, "Menu da mensagem (clique fora)", '[aria-label="Opções da mensagem"]', () => p.mouse.click(20, 780));
  // Escolher um item: a ação roda na hora (aviso de cópia) e o menu sai animado.
  await bubble().click({ button: "right" });
  await p.waitForSelector('[aria-label="Opções da mensagem"]');
  await p.waitForTimeout(300);
  await p.evaluate(() => window.__mark("escolher Copiar"));
  await watchExit(p, '[aria-label="Opções da mensagem"]');
  await p.getByRole("menuitem", { name: "Copiar", exact: true }).click();
  const sel = await exitResult(p);
  check(sel.closing && sel.gone !== null && sel.gone <= 300, "Menu da mensagem: escolher um item também sai animado", sel);
  await p.waitForSelector(".toast", { timeout: 1500 });
  check((await p.locator(".toast").count()) >= 1, "a ação do item rodou na hora (o aviso apareceu)");
  // Aviso: sai deslizando e esmaecendo.
  await p.waitForTimeout(350);
  await exitChecks(p, check, "Aviso (X)", ".toast", () => p.getByLabel("Fechar aviso").first().click(), { below: chatStill });
  // Dois avisos: o que sai não leva o outro junto.
  await p.evaluate(() => window.__mark("dois avisos"));
  for (let i = 0; i < 2; i++) {
    await bubble().click({ button: "right" });
    await p.getByRole("menuitem", { name: "Copiar", exact: true }).click();
    await p.waitForTimeout(450);
  }
  const before = await p.locator(".toast").count();
  await p.getByLabel("Fechar aviso").first().click();
  await p.waitForTimeout(60);
  const mid = { total: await p.locator(".toast").count(), saindo: await p.locator(".toast[data-closing]").count() };
  await p.waitForTimeout(350);
  const after = await p.locator(".toast").count();
  check(before >= 2 && mid.saindo === 1 && mid.total === before && after === before - 1, "Aviso: o que sai fica na pilha até acabar; o outro continua", { before, mid, after });
  await swallowToast(p);
  await p.waitForTimeout(400);
  check((await p.locator(".toast").count()) === 0, "avisos todos fora do DOM");
});

await exitScene("Seletor de emoji", async (check) => {
  const btn = () => p.locator('button[aria-label="Emojis"]');
  await btn().click();
  await p.waitForSelector(".emoji-picker");
  await settle(p, 350);
  await exitChecks(p, check, "Emoji (Esc)", ".emoji-picker", () => p.keyboard.press("Escape"), { below: chatStill });
  await btn().click();
  await p.waitForSelector(".emoji-picker");
  await p.waitForTimeout(350);
  await exitChecks(p, check, "Emoji (botão)", ".emoji-picker", () => btn().click());
  // Reabrir durante a saída.
  await btn().click();
  await p.waitForSelector(".emoji-picker");
  await p.waitForTimeout(350);
  await p.keyboard.press("Escape");
  await p.waitForTimeout(70);
  await p.evaluate(() => document.querySelector('button[aria-label="Emojis"]').click());
  await p.waitForTimeout(500);
  check((await p.locator(".emoji-picker").count()) === 1 && (await p.locator(".emoji-picker[data-closing]").count()) === 0, "Emoji: reabrir durante a saída deixa um seletor só, aberto");
  await p.keyboard.press("Escape");
  await p.waitForTimeout(400);
});

// ---------- microinterações (cenário 9) ----------
// Só animam na troca feita com a tela aberta; nada aqui pode rodar ao abrir a conversa ou a tela.
const update = (p, m) => p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:update", { detail: m })), m);
const script = (list) => list.filter((x) => !x.css);
await p.route("**/star", (r) => r.fulfill({ json: { message: null, synced: true } }));
await p.locator(".chat-item", { hasText: "Mariana" }).first().click();
await p.waitForSelector(".message-row");
await p.waitForTimeout(900);
jid = (await p.evaluate(() => fetch("/api/chats").then((x) => x.json()))).find((c) => c.name.startsWith("Mariana")).jid;

await scene(p, "9 microinterações · enviar e microfone", async (check) => {
  const field = p.locator("textarea").first();
  check((await anims(p, ".composer")).length === 0, "conversa aberta: nada animando no campo de resposta");
  await p.evaluate(() => window.__mark("digitar a primeira letra"));
  await field.pressSequentially("O");
  await p.waitForTimeout(50);
  const a = script(await anims(p, ".composer"));
  check(a.some((x) => /^button/.test(x.el) && x.props.includes("transform")), "primeira letra: o botão Enviar entra com quique", a);
  check(a.every((x) => x.props.every((k) => ALLOWED.includes(k))), "só transform, opacity e clip-path", a);
  check((await p.locator(".composer button[type=submit]").count()) === 1 && (await p.locator(".composer__mic").count()) === 0, "um botão só no fim (enviar no lugar do microfone)");
  await p.waitForTimeout(450);
  await p.evaluate(() => window.__mark("continuar digitando"));
  await field.pressSequentially("k, confirmado", { delay: 25 });
  check(script(await anims(p, ".composer")).length === 0, "continuar digitando não anima o botão de novo (sem piscar por tecla)");
  await p.evaluate(() => window.__mark("apagar tudo"));
  await field.fill("");
  await p.waitForTimeout(40);
  const b = script(await anims(p, ".composer"));
  check(b.some((x) => /^button/.test(x.el) && x.ms <= 160), "campo vazio: o microfone volta em até 160 ms", b);
  await p.waitForTimeout(300);
  check((await anims(p, ".composer")).length === 0, "nenhuma animação sobrando");
});

await scene(p, "9 microinterações · reação, favorita e fixada", async (check) => {
  const m = message(jid, `REACT-${seq}`, "Pode reagir a esta mensagem.");
  await p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:message", { detail: m })), m);
  await p.waitForTimeout(700);
  await p.evaluate(() => window.__mark("reação nova"));
  const one = { ...m, reactions: [{ emoji: "👍", fromMe: false, name: "Mariana" }] };
  await update(p, one);
  await p.waitForTimeout(60);
  const a = script(await anims(p, ".reactions"));
  check(a.length === 1 && a[0].props.includes("transform"), "a reação nova quica", a);
  await p.waitForTimeout(600);
  check((await anims(p, ".reactions")).length === 0, "reação: nenhuma animação sobrando");
  await update(p, { ...one, reactions: [...one.reactions, { emoji: "❤️", fromMe: true, name: "Você" }] });
  await p.waitForTimeout(60);
  const b = script(await anims(p, ".reactions"));
  check(b.length === 1, "segunda reação: só a nova quica, a que já estava fica parada", b);
  await p.waitForTimeout(600);

  await p.evaluate(() => window.__mark("favoritar"));
  await p.locator(".bubble", { hasText: "Pode reagir a esta mensagem." }).click({ button: "right" });
  await p.getByRole("menuitem", { name: "Favoritar" }).click();
  await p.waitForSelector(".bubble__star");
  await p.waitForTimeout(40);
  const c = script(await anims(p, ".bubble__star"));
  check(c.length === 1 && c[0].props.includes("transform"), "a estrela da mensagem favoritada quica", c);
  await p.waitForTimeout(700);
  await swallowToast(p);

  await p.evaluate(() => window.__mark("fixar conversa"));
  const chats = await p.evaluate(() => fetch("/api/chats").then((x) => x.json()));
  const shown = await p.locator(".chat-item").allInnerTexts();
  const target = chats.find((c) => !c.pinnedAt && c.jid !== jid && shown.some((t) => t.includes(c.name)));
  const flags = await p.locator(".chat-item__flag").count();
  await p.evaluate((chat) => window.__sse.chat(chat), { ...target, pinnedAt: Date.now() });
  await p.waitForTimeout(60);
  const d = script(await anims(p, ".chat-item__flag"));
  check((await p.locator(".chat-item__flag").count()) === flags + 1 && d.length === 1, "o alfinete da conversa fixada agora quica (os outros não)", { d, antes: flags, depois: await p.locator(".chat-item__flag").count(), alvo: target?.name });
  await p.waitForTimeout(700);
  await p.evaluate((chat) => window.__sse.chat(chat), target);
  await p.waitForTimeout(500);
});

await scene(p, "9 microinterações · aba, selo de conexão e anexo", async (check) => {
  await p.getByLabel("Abrir configurações").click();
  await p.waitForSelector(".drawer__panel--settings");
  await settle(p, 500);
  check(script(await anims(p, ".drawer__body")).length === 0, "abrir as Configurações não anima o conteúdo da aba em separado");
  await p.evaluate(() => window.__mark("trocar de aba"));
  await p.getByRole("tab", { name: "Aparência" }).click();
  await p.waitForTimeout(40);
  const a = script(await anims(p, ".drawer__body"));
  check(a.some((x) => /drawer__body/.test(x.el) && x.props.includes("opacity") && x.ms <= 220), "trocar de aba: o conteúdo entra em até 220 ms", a);
  await p.waitForTimeout(350);
  await p.keyboard.press("Escape");
  await settle(p, 450);

  await p.evaluate(() => window.__mark("selo de conexão"));
  const { connection } = await p.evaluate(() => fetch("/api/state").then((x) => x.json()));
  check((await anims(p, ".pill")).length === 0, "selo de conexão parado enquanto nada muda");
  await p.evaluate((c) => window.__sse.connection(c), { ...connection, status: "reconectando" });
  await p.waitForTimeout(50);
  const b = script(await anims(p, ".pill"));
  check(b.length >= 1 && b.every((x) => x.props.every((k) => ALLOWED.includes(k))), "o selo dá um toque quando o estado da conexão muda", b);
  await p.waitForTimeout(350);
  await p.evaluate((c) => window.__sse.connection(c), { ...connection, status: "conectado" });
  await p.waitForTimeout(400);

  await p.evaluate(() => window.__mark("anexo na bandeja"));
  await p.locator(".composer input[type=file]").setInputFiles({ name: "voucher.png", mimeType: "image/png", buffer: PNGS["IMG-PAISAGEM"] });
  await p.waitForSelector(".attachment");
  const c = await anims(p, ".attachment");
  check(c.some((x) => x.css && x.nome === "motion-pop-in"), "o anexo entra na bandeja animado", c);
  await p.waitForTimeout(350);
  await p.locator(".attachment button").last().click();
  await p.waitForTimeout(300);
  check((await p.locator(".attachment").count()) === 0, "anexo tirado da bandeja (nada foi enviado)");
  // Barra de gravação e telas vazias: só a regra (gravar exige microfone, que o roteiro não usa).
  const rules = await p.evaluate(() => ["recording", "empty"].map((cls) => { const el = document.body.appendChild(Object.assign(document.createElement("div"), { className: cls })); const n = getComputedStyle(el).animationName; el.remove(); return n; }));
  check(rules.every((n) => n === "motion-fade-in"), "barra de gravação e telas vazias entram com esmaecer", rules);
});

// ---------- prints do meio do movimento (PRINTS=1) ----------
if (process.env.PRINTS) {
  mkdirSync(`${out}/prints`, { recursive: true });
  // Para todas as animações no instante `ms` do movimento, tira o print e solta.
  const freeze = async (name, ms, wait = 40) => {
    await p.waitForTimeout(wait);
    const n = await p.evaluate((ms) => {
      window.__frozen = document.getAnimations().filter((a) => a.effect?.getTiming().iterations !== Infinity && a.playState === "running");
      for (const a of window.__frozen) { a.pause(); a.currentTime = ms; }
      return window.__frozen.length;
    }, ms);
    await p.screenshot({ path: `${out}/prints/${name}.png` });
    console.log(`print  ${name} (${n} animações paradas em ${ms} ms)`);
    await p.evaluate(() => { for (const a of window.__frozen) a.play(); });
  };
  // Quem sai é tirado da tela por um temporizador de ~190 ms: segura esses temporizadores enquanto o print é tirado.
  const holdTimers = () => p.evaluate(() => { const st = window.setTimeout; window.__st = st; window.setTimeout = (fn, ms, ...a) => st(fn, ms >= 150 && ms <= 260 ? 2500 : ms, ...a); });
  const freeTimers = () => p.evaluate(() => { window.setTimeout = window.__st; });
  await swallowToast(p);
  await p.waitForTimeout(400);

  await receive(p, jid, "Combinado, o motorista já está a caminho.");
  await freeze("receber", 50, 0);
  await p.waitForTimeout(700);

  await p.locator("textarea").first().fill("Perfeito, obrigada!");
  await p.keyboard.press("Enter");
  await freeze("enviar", 50, 0);
  await p.waitForTimeout(1800);

  const all = await p.evaluate(() => fetch("/api/chats").then((x) => x.json()));
  const shown = await p.locator(".chat-item").allInnerTexts();
  const other = all.find((c) => shown.at(-1)?.includes(c.name)) ?? all.at(-1);
  const m = message(other.jid, `PRINT-${seq}`, "Segue o comprovante do pagamento.");
  await p.evaluate(({ m, chat }) => window.__sse.message({ message: m, chat }), { m, chat: { ...other, lastAt: m.at, lastText: m.text, lastFromMe: false, unread: (other.unread ?? 0) + 1 } });
  await freeze("lista", 110, 60);
  await p.waitForTimeout(800);

  await p.getByLabel("Abrir configurações").click();
  await p.waitForSelector(".drawer__panel--settings");
  await freeze("configuracoes-abrindo", 90);
  await p.waitForTimeout(500);
  await holdTimers();
  await p.keyboard.press("Escape");
  await freeze("configuracoes-saindo", 90);
  await freeTimers();
  await p.waitForTimeout(2800);

  await openWithMedia(p, "Carlos");
  await p.waitForTimeout(600);
  await p.locator('img[data-media-id="IMG-PAISAGEM"]').click();
  await p.waitForSelector(".viewer-shell .zoomable img");
  await freeze("imagem-abrindo", 110, 70);
  await p.waitForTimeout(700);
  await p.screenshot({ path: `${out}/prints/imagem-aberta.png` });
  await p.keyboard.press("Escape");
  await p.waitForTimeout(600);
}

const errors = [...p.errors];
await close(p);

// ---------- "Reduzir animações": nada pode rodar ----------
for (const how of ["sistema", "app"]) {
  p = await open(how === "sistema" ? "reduzido" : "reduzido-app", { reduced: how === "sistema", appReduced: how === "app" });
  p.reduced = true;
  if (how === "app") await p.evaluate(() => { document.documentElement.dataset.motion = "reduced"; });
  jid = await openChat(p, "Mariana");
  await p.waitForTimeout(500);
  await scene(p, `10 reduzir animações (${how})`, async (check) => {
    const seen = [];
    const watch = async () => { for (let i = 0; i < 6; i++) { seen.push(...(await anims(p))); await p.waitForTimeout(40); } };
    await receive(p, jid, "Mensagem com animações reduzidas.");
    await watch();
    const chats = await p.evaluate(() => fetch("/api/chats").then((x) => x.json()));
    const target = chats.at(-1);
    const m = message(target.jid, `LIST-${seq}`, "Outra conversa, animações reduzidas.");
    await p.evaluate(({ m, chat }) => window.__sse.message({ message: m, chat }), { m, chat: { ...target, lastAt: m.at, lastText: m.text, unread: 1 } });
    await watch();
    await p.locator("textarea").first().pressSequentially("Oi");
    await watch();
    await p.locator("textarea").first().fill("");
    await watch();
    const r = message(jid, `REACT-${seq}`, "Reação com animações reduzidas.");
    await p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:message", { detail: m })), r);
    await p.waitForTimeout(100);
    await p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:update", { detail: m })), { ...r, reactions: [{ emoji: "👍", fromMe: false, name: "Mariana" }] });
    await watch();
    check((await p.locator(".reaction").count()) >= 1, "a reação aparece mesmo sem animação");
    check(seen.length === 0, "nenhuma animação roda (mensagem, lista, botão de enviar e reação)", seen.slice(0, 5));
    check(await atBottom(p), "a conversa termina rolada no fim");
    // Visualizador: abre e fecha sem animação nenhuma, e fecha na hora.
    await openWithMedia(p, "Carlos");
    await p.locator('img[data-media-id="IMG-PAISAGEM"]').click();
    await p.waitForSelector(".viewer-shell");
    const viewer = [];
    for (let i = 0; i < 5; i++) { viewer.push(...(await anims(p))); await p.waitForTimeout(40); }
    await p.keyboard.press("Escape");
    const goneAt = await p.evaluate(() => new Promise((done) => { const t0 = performance.now(); const f = () => (document.querySelector(".viewer-shell") ? (performance.now() - t0 > 1000 ? done(null) : requestAnimationFrame(f)) : done(performance.now() - t0)); f(); }));
    check(viewer.length === 0, "visualizador: nenhuma animação ao abrir", viewer.slice(0, 5));
    check(goneAt !== null && goneAt <= 50, "visualizador: fecha na hora", goneAt);
    // Configurações, um menu e um modal: abrem e fecham sem animação e saem na hora.
    await p.getByLabel("Abrir configurações").click();
    await p.waitForSelector(".drawer__panel--settings");
    const settings = [];
    for (let i = 0; i < 4; i++) { settings.push(...(await anims(p, ".drawer"))); await p.waitForTimeout(40); }
    await p.getByRole("tab", { name: "Aparência" }).click();
    for (let i = 0; i < 3; i++) { settings.push(...(await anims(p, ".drawer"))); await p.waitForTimeout(40); }
    await watchExit(p, ".drawer");
    await p.keyboard.press("Escape");
    const sOut = await exitResult(p);
    check(settings.length === 0, "configurações: nenhuma animação ao abrir nem ao trocar de aba", settings.slice(0, 5));
    check(sOut.gone !== null && sOut.gone <= 100 && sOut.anims === 0 && !sOut.closing, "configurações: saem na hora, sem animação", sOut);
    await p.locator(".chat-item").nth(2).click({ button: "right" });
    await p.waitForSelector(".ctx-menu--chat");
    await watchExit(p, ".ctx-menu--chat");
    await p.keyboard.press("Escape");
    const mOut = await exitResult(p);
    check(mOut.gone !== null && mOut.gone <= 100 && mOut.anims === 0 && !mOut.closing, "menu: sai na hora, sem animação", mOut);
    await p.getByLabel("Mensagens favoritas").click();
    await p.waitForSelector(".modal");
    await watchExit(p, ".modal");
    await p.keyboard.press("Escape");
    const dOut = await exitResult(p);
    check(dOut.gone !== null && dOut.gone <= 100 && dOut.anims === 0 && !dOut.closing, "modal: sai na hora, sem animação", dOut);
  });
  errors.push(...p.errors);
  await close(p);
}

results.push({ cena: "console", conferencias: [{ ok: errors.length === 0, text: "sem erros no console", extra: errors }] });
if (errors.length) { failed++; console.log(`FALHOU console · ${errors.join(" | ")}`); }
writeFileSync(`${out}/animacoes.json`, JSON.stringify(results, null, 2));
const lines = results.map((r) => {
  const bad = (r.conferencias ?? []).filter((c) => !c.ok).map((c) => c.text);
  return `| ${r.cena} | ${r.erro || bad.length ? `FALHOU: ${[r.erro, ...bad].filter(Boolean).join("; ").replaceAll("|", "/")}` : "ok"} | ${r.quadros ? `${r.quadros.max} ms` : ""} | ${r.quadros ? `${r.quadros.p95} ms` : ""} |`;
});
writeFileSync(`${out}/resumo.md`, [`### Animações: ${failed ? `${failed} conferência(s) falharam` : "tudo certo"}`, "", `Quadros ${framesStrict ? `com limite (máx ${FRAME_MAX} ms, p95 ${FRAME_P95} ms)` : "só relatados"}${process.env.SEM_VIDEO ? ", sem gravar vídeo" : ", gravando vídeo"}.`, "", "| Cena | Resultado | Quadro mais longo | p95 |", "|---|---|---|---|", ...lines, ""].join("\n"));
await browser.close();
console.log(failed ? `${failed} conferência(s) falharam${measureOnly ? " (só medindo)" : ""}.` : "Tudo certo.");
process.exit(failed && !measureOnly ? 1 : 0);
