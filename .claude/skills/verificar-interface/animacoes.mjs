// Animações da interface, sem WhatsApp: finge "Conectado" só no navegador, simula os eventos do servidor
// (mensagem recebida, enviada, conversa que sobe na lista), grava vídeo e mede o tempo de cada quadro.
// Nada é enviado: o POST de envio é respondido aqui dentro.
//
// Uso: build de produção (`pnpm build`; o React de desenvolvimento é 3x mais lento e falseia a medida),
// servidor no ar com `WA_DISABLED=1 pnpm serve` e os dois seeds (seed.ts e seed-longo.ts);
//   PLAYWRIGHT_CORE=<pasta com node_modules/playwright-core> node animacoes.mjs <pasta-de-saída> [--so-medir]
//   CHROMIUM=<executável> para usar um Chromium já instalado; INBOX_URL para outra porta.
// Sai com código 1 se alguma conferência falhar (com --so-medir só relata: serve para gravar o "antes").
// Durações e curvas vêm de ui/motion.ts (MOTION e STAGGER): o roteiro não tem tempo de animação próprio.
// ESTILO=classico|minimal|glass: estilo visual da passada (padrão classico). O Clássico roda todas as cenas;
// Minimalista e Vidro rodam só as principais (`principal: true`). A preferência volta ao valor de antes no fim.
// FATIA=movimento|reduzido: roda só parte da passada (sem ela, tudo). "movimento" são as cenas com animações ligadas;
// "reduzido", as de "Reduzir animações". As duas juntas são a passada inteira: o CI roda cada uma num job.
// Cada servidor atende uma passada por vez (o estilo fica gravado nele): em paralelo, só com um servidor para cada.
// SEM_VIDEO=1 não grava (a gravação pesa: para medir quadros com folga, rode também sem ela).
// QUADROS=relatar: o tempo de quadro é só relatado, sem reprovar (máquina do CI, sem placa de vídeo, não
// serve de régua de fluidez); as conferências de comportamento continuam valendo.
// PRINTS=1: no fim, congela cada movimento no meio e tira um print em <saída>/prints/ (animação não aparece
// em print comum; serve para o PR). Não confere nada: use junto com --so-medir.
// LENTO=<n>: cada página roda com a CPU <n> vezes mais lenta (CDP), para ver o roteiro numa máquina fraca. As
// conferências que só medem tempo real passam a ser relatadas, sem reprovar (as de comportamento continuam valendo).
// Cena com quadro acima de 100 ms (navegador parado): essas conferências de tempo real também são só relatadas.
// Regra para conferência nova: não ler depois de uma espera fixa. Arme a leitura antes da ação (`__quando`) e leia
// movimento pela curva da animação (`__curva`), que não depende de quantos quadros a máquina dá.
// Gera <saída>/animacoes.webm, <saída>/reduzido.webm, <saída>/reduzido-app.webm, <saída>/animacoes.json
// e <saída>/resumo.md (tabela das cenas, para o resumo do job).
import { createRequire } from "node:module";
import { mkdirSync, writeFileSync } from "node:fs";
import { deflateSync } from "node:zlib";
import { MOTION, STAGGER, VIEWER_READY_WAIT } from "../../../ui/motion.ts";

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
// Cena com quadro acima disto: o navegador ficou parado, e prazo de tempo real medido nela não diz nada do app.
const TRAVADO = 2 * FRAME_MAX;
// Folga sobre a ficha: ida e volta do Playwright mais alguns quadros.
const FOLGA = 130;
const LENTO = Number(process.env.LENTO) || 0;

const STYLES = { classico: ["classic", "Clássico"], minimal: ["minimal", "Minimalista"], glass: ["glass", "Vidro"] };
const chosen = STYLES[process.env.ESTILO || "classico"];
if (!chosen) throw new Error(`ESTILO inválido: ${process.env.ESTILO}. Use ${Object.keys(STYLES).join(", ")}.`);
const [uiStyle, styleName] = chosen;
const full = uiStyle === "classic";
const fatia = process.env.FATIA || "tudo";
const FATIAS = { tudo: "", movimento: ", só com movimento", reduzido: ", só com animações reduzidas" };
if (!Object.hasOwn(FATIAS, fatia)) throw new Error(`FATIA inválida: ${fatia}. Use movimento ou reduzido.`);
const comMovimento = fatia !== "reduzido";
const comReduzido = fatia !== "movimento";
const passName = `estilo ${styleName} (${full ? "todas as cenas" : "cenas principais"}${FATIAS[fatia]})`;

// A preferência de estilo é do servidor: grava a da passada e devolve a anterior no fim, mesmo se o roteiro quebrar.
async function api(path, body) {
  const r = await fetch(new URL(path, url), body ? { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify(body) } : {});
  if (!r.ok) throw new Error(`${path}: ${r.status} ${await r.text()}`);
  return r.json();
}
const originalStyle = (await api("api/state")).prefs.uiStyle;
const restoreStyle = () => api("api/settings", { prefs: { uiStyle: originalStyle } });
const abort = async (e) => {
  console.error(e);
  await restoreStyle().catch((x) => console.error(`Não devolvi o estilo "${originalStyle}": ${x}`));
  process.exit(1);
};
for (const event of ["uncaughtException", "unhandledRejection", "SIGINT", "SIGTERM"]) process.once(event, abort);
await api("api/settings", { prefs: { uiStyle } });
console.log(`Passada: ${passName}.`);

// Sem os tratadores do Playwright: quem encerra é `abort`, depois de devolver o estilo.
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"], handleSIGINT: false, handleSIGTERM: false });
const results = [];
let failed = 0;

function initScript(MOTION) {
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
  // Fichas que a animação usa (mesma duração e mesma curva, na escrita do navegador). `exit` e `fade` são iguais.
  const written = (easing) => new KeyframeEffect(null, null, { easing }).getTiming().easing;
  // Script leva a curva nas opções; no CSS a `animation-timing-function` fica nos quadros.
  const curve = (a) => { const e = a.effect.getTiming().easing; return e !== "linear" ? e : (a.effect.getKeyframes()[0]?.easing ?? e); };
  window.__props = (a) => [...new Set((a.effect.getKeyframes?.() ?? []).flatMap((k) => Object.keys(k)))].filter((k) => !["offset", "easing", "composite", "computedOffset"].includes(k));
  window.__fichas = (a) => Object.entries(MOTION).filter(([, f]) => Math.round(Number(a.effect.getTiming().duration)) === f.duration && curve(a) === written(f.easing)).map(([n]) => n);
  // Animações em curso, fora as que giram sem fim (spinner) e as zeradas por "Reduzir animações".
  window.__anims = (selector) => document.getAnimations().flatMap((a) => {
    const timing = a.effect?.getTiming?.() ?? {};
    const el = a.effect?.target;
    if (!el || timing.iterations === Infinity || !(Number(timing.duration) > 1) || a.playState !== "running") return [];
    if (selector && !el.closest(selector)) return [];
    // O medidor de volume da gravação acompanha o microfone o tempo todo: não é movimento de tela.
    if (el.parentElement?.classList.contains("recording__meter")) return [];
    const props = [...new Set((a.effect.getKeyframes?.() ?? []).flatMap((k) => Object.keys(k)))].filter((k) => !["offset", "easing", "composite", "computedOffset"].includes(k));
    return [{ css: typeof CSSAnimation !== "undefined" && a instanceof CSSAnimation, transicao: typeof CSSTransition !== "undefined" && a instanceof CSSTransition, proprio: !!selector && el.matches(selector), el: `${el.tagName.toLowerCase()}.${String(el.className).split(" ")[0]}`, nome: a.animationName ?? a.transitionProperty ?? "script", props, ms: Math.round(Number(timing.duration)), fichas: window.__fichas(a) }];
  });
  // O `setTimeout` de verdade, para o roteiro não cair no relógio fingido dos avisos (`relogio`).
  window.__st0 = window.setTimeout.bind(window);
  window.__quadro = () => new Promise((ok) => requestAnimationFrame(ok));
  // Lê no instante em que `ler` passa a devolver algo: na própria mutação que causou a troca (o quadro é a
  // reserva). Arme antes da ação; não depende de quanto a máquina demora para responder ao roteiro. null: passou `ms`.
  window.__quando = (ler, ms = 5000) => new Promise((done) => {
    const t0 = performance.now();
    let fim = false;
    const tentar = () => {
      if (fim) return;
      const r = ler() ?? null;
      if (r === null && performance.now() - t0 <= ms) return;
      fim = true;
      observer.disconnect();
      done(r);
    };
    const observer = new MutationObserver(tentar);
    observer.observe(document.documentElement, { subtree: true, childList: true, attributes: true, characterData: true });
    const step = () => { tentar(); if (!fim) requestAnimationFrame(step); };
    requestAnimationFrame(step);
  });
  // A curva das animações de `el`, lida adiantando o relógio delas em passos de 8 ms e devolvendo: a pose em
  // cada passo (ou o que `ler` devolver). Lista vazia: nada animando.
  window.__curva = (el, ler) => {
    // As pausadas ficam como estão: na saída, o CSS segura a entrada no quadro em que estava.
    const vivas = el.getAnimations().filter((a) => a.playState !== "paused" && Number(a.effect.getTiming().duration) > 1);
    if (!vivas.length) return [];
    const era = vivas.map((a) => ({ a, t: a.currentTime ?? 0, rodava: a.playState === "running" }));
    for (const a of vivas) a.pause();
    const fim = Math.max(...vivas.map((a) => Number(a.effect.getComputedTiming().endTime))) - 0.01;
    const pose = () => {
      const cs = getComputedStyle(el);
      const m = new DOMMatrixReadOnly(cs.transform);
      return { escala: +m.a.toFixed(4), x: +m.e.toFixed(2), y: +m.f.toFixed(2), opacidade: +(+cs.opacity).toFixed(3) };
    };
    const passos = [];
    for (let t = 0; ; t += 8) {
      for (const a of vivas) a.currentTime = Math.min(t, fim);
      passos.push((ler ?? pose)());
      if (t >= fim) break;
    }
    for (const { a, t, rodava } of era) { a.currentTime = t; if (rodava) a.play(); }
    return passos;
  };
  /** Animações de entrada em curso em `s` (CSS, fora as transições). */
  window.__entrando = (s) => [...document.querySelectorAll(s)].flatMap((el) => el.getAnimations()).filter((a) => a instanceof CSSAnimation && a.playState === "running").map((a) => ({ nome: a.animationName, atraso: a.effect.getTiming().delay, fichas: window.__fichas(a) }));
  // Primeiro quadro da animação de `sel` (ângulo, escala e opacidade), com ela parada no instante 0 e solta.
  window.__primeiro = (sel) => {
    const a = document.querySelector(sel)?.getAnimations()[0];
    if (!a) return null;
    const era = a.currentTime;
    a.pause();
    a.currentTime = 0;
    const estilo = getComputedStyle(a.effect.target);
    const m = new DOMMatrixReadOnly(estilo.transform);
    const quadro = { graus: Math.round((Math.atan2(m.b, m.a) * 180) / Math.PI), escala: +Math.hypot(m.a, m.b).toFixed(2), opacidade: +estilo.opacity };
    a.currentTime = era;
    a.play();
    return quadro;
  };
  // Pose de cada aviso, do da frente (o primeiro na tela) para o mais antigo.
  window.__pilha = () => [...document.querySelectorAll(".toast")].map((el) => {
    const cs = getComputedStyle(el);
    const m = new DOMMatrixReadOnly(cs.transform);
    const r = el.getBoundingClientRect();
    return { texto: el.querySelector("span").textContent.slice(0, 40), papel: el.getAttribute("role"), saindo: el.hasAttribute("data-closing"), y: +m.f.toFixed(1), escala: +m.a.toFixed(3), opacidade: +(+cs.opacity).toFixed(2), z: +cs.zIndex, topo: +r.top.toFixed(1), base: +r.bottom.toFixed(1), meio: +(r.x + r.width / 2).toFixed(1), x: +r.x.toFixed(1), direita: +r.right.toFixed(1), altura: el.offsetHeight, conteudo: Math.max(...[...el.children].map((c) => +getComputedStyle(c).opacity)) };
  });
}

async function open(name, { reduced = false, appReduced = false, storage = null } = {}) {
  const ctx = await browser.newContext({
    viewport: { width: 1280, height: 800 }, locale: "pt-BR", colorScheme: "light",
    reducedMotion: reduced ? "reduce" : "no-preference",
    ...(process.env.SEM_VIDEO ? {} : { recordVideo: { dir: out, size: { width: 1280, height: 800 } } }),
  });
  const p = await ctx.newPage();
  if (LENTO) await (await ctx.newCDPSession(p)).send("Emulation.setCPUThrottlingRate", { rate: LENTO });
  p.errors = [];
  // No 500 o endereço vai junto: a cena dos avisos finge um e precisa descartar só o dela.
  p.on("console", (m) => { if (m.type() === "error" && !/api\/photo\//.test(m.location().url ?? "") && !/404/.test(m.text())) p.errors.push((/status of 500/.test(m.text()) ? `${m.text()} ${m.location().url}` : m.text()).slice(0, 250)); });
  p.on("response", (r) => { if (r.status() >= 500) p.errors.push(`${r.status()} ${r.url().slice(0, 120)}`); });
  p.on("pageerror", (e) => p.errors.push(String(e).slice(0, 200)));
  if (appReduced) await p.addInitScript(() => { window.__appReduced = true; });
  await p.addInitScript(initScript, MOTION);
  if (storage) await p.addInitScript((itens) => { for (const [k, v] of Object.entries(itens)) localStorage.setItem(k, v); }, storage);
  // Sem WhatsApp (WA_DISABLED) o perfil responde 500; aqui ele vem vazio, como de um contato sem recado.
  await p.route("**/api/profile/**", (r) => r.fulfill({ json: { about: null, aboutAt: null, blocked: false, group: null } }));
  await p.route("**/api/state", async (r) => { const res = await r.fetch({ maxRetries: 2 }); const j = await res.json(); j.connection.status = "conectado"; if (appReduced) j.prefs = { ...j.prefs, reduceMotion: true }; await r.fulfill({ response: res, json: j }); });
  // Mensagens "enviadas" nesta sessão: o servidor não as tem, então entram na releitura do fim da conversa.
  p.sent = [];
  await p.route(/\/api\/chats\/[^/]+\/messages$/, async (r) => {
    if (r.request().method() !== "GET") return r.fallback();
    const res = await r.fetch({ maxRetries: 2 }); // o servidor fecha conexão ociosa: sem repetir, um "socket hang up" derruba o roteiro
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
  await p.route("**/api/quick-replies", (r) => (r.request().method() === "GET" ? r.fulfill({ json: RAPIDAS }) : r.fallback()));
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
  await p.waitForSelector(`html[data-style="${uiStyle}"]`, { state: "attached", timeout: 5000 });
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

const RAPIDAS = ["bomdia", "boasvindas", "boanoite", "confirmado", "endereco", "pix", "placa", "voo"].map((shortcut) => ({ shortcut, text: `Resposta rápida de teste: ${shortcut}.` }));

let seq = 0;
function message(chatJid, id, text, fromMe = false) {
  return { chatJid, id, fromMe, at: Date.now() + seq++, text, kind: "text", media: null, contacts: null, quoted: null, deleted: false, sender: null, ack: fromMe ? 0 : null, editedAt: null, reactions: [], extra: null, poll: null, starred: false, forwarded: 0 };
}

/** Abre a conversa `nome` esteja ela aberta ou não (`openChat` espera a busca das mensagens, que só acontece na troca). */
const irPara = async (p, nome) => {
  await p.locator(".chat-item", { hasText: nome }).first().click();
  await p.locator(".chat-pane__name", { hasText: nome }).waitFor();
  await p.waitForSelector(".message-row");
  return (await p.evaluate(() => fetch("/api/chats").then((x) => x.json()))).find((c) => c.name.startsWith(nome))?.jid;
};
async function openChat(p, name) {
  const rq = p.waitForRequest((r) => /\/messages/.test(r.url()));
  await p.locator(".chat-item", { hasText: name }).first().click();
  const jid = decodeURIComponent((await rq).url().match(/chats\/([^/]+)\/messages/)[1]);
  await p.waitForSelector(".message-row");
  return jid;
}

// ---------- tempos, sempre pelas fichas ----------
/** `usa(anim, "fast")`: a animação lida por `anims` tem a duração e a curva da ficha. */
const usa = (anim, ficha) => !!anim?.fichas?.includes(ficha);
/** `esperaFicha(p, "panel", itens?)`: espera a ficha (mais a cascata de `itens`, `itens` - 1 passos) com folga. */
const esperaFicha = (p, ficha, itens = 1) => p.waitForTimeout(MOTION[ficha].duration + (itens - 1) * STAGGER.item + FOLGA);
/** `esperaAnims(p, sel)`: espera acabarem as animações em `sel`; falha se alguma ficar presa por 10 s. */
const esperaAnims = (p, sel) => p.waitForFunction((s) => !window.__anims(s).length, sel, { timeout: 10_000 });
/** Repete `fn` até ela ser verdadeira ou passarem `ms`; devolve o que ela disse por último. */
const ate = async (fn, ms = 5000) => {
  const fim = Date.now() + ms;
  let r = await fn();
  while (!r && Date.now() < fim) { await new Promise((ok) => setTimeout(ok, 40)); r = await fn(); }
  return r;
};
/** Espera o elemento sair do DOM (teto folgado); quem confere que saiu é o `check` seguinte. */
const sumiu = (p, sel) => p.waitForSelector(sel, { state: "detached", timeout: 10_000 }).catch(() => undefined);
/** Conferência que só mede tempo real: com LENTO, ou em cena com quadro acima de TRAVADO, é relatada e não reprova. */
const noPrazo = (check, ok, text, extra) => {
  if (LENTO && !ok) console.log(`         fora do prazo (só relatado com LENTO): ${text} (${JSON.stringify(extra)?.slice(0, 200)})`);
  check(!!LENTO || ok, text, extra, true);
};
/** Junta, a cada quadro e a cada mutação, o que anima em `sel` (entradas CSS; com `todas`, qualquer animação). Leia com `viu`. */
const vigiaNada = (p, sel, todas = false) => p.evaluate(({ sel, todas }) => {
  const visto = [];
  const olha = () => visto.push(...(todas ? window.__anims(sel) : window.__entrando(sel)));
  const observer = new MutationObserver(olha);
  observer.observe(document.body, { subtree: true, childList: true, attributes: true });
  let id;
  const step = () => { olha(); id = requestAnimationFrame(step); };
  step();
  window.__viu = () => { olha(); observer.disconnect(); cancelAnimationFrame(id); return visto; };
}, { sel, todas });
const viu = (p) => p.evaluate(() => window.__viu());
/** `const q = await vigiaQuique(p, sel); ...gatilho...; await q()`: quanto o `transform` passa do alvo (escala, x, y), lido na própria curva. */
async function vigiaQuique(p, sel) {
  await p.evaluate((sel) => {
    window.__quique = window.__quando(() => {
      const el = document.querySelector(sel);
      if (!el?.getAnimations().some((a) => Number(a.effect.getTiming().duration) > 1 && window.__props(a).includes("transform"))) return null;
      const curva = window.__curva(el);
      const passou = {};
      for (const k of ["escala", "x", "y"]) {
        const alvo = curva.at(-1)[k];
        const de = curva.find((f) => Math.abs(f[k] - alvo) > 0.001)?.[k];
        passou[k] = de === undefined ? 0 : +Math.max(0, ...curva.map((f) => (f[k] - alvo) * Math.sign(alvo - de))).toFixed(4);
      }
      return { passos: curva.length, passou };
    });
  }, sel);
  return async () => (await p.evaluate(() => window.__quique)) ?? { passos: 0, passou: { escala: 0, x: 0, y: 0 } };
}

// Conversa `name` com uma foto paisagem, uma retrato e um álbum de duas fotos, mais um texto no fim.
async function openWithMedia(p, name) {
  const chats = await p.evaluate(() => fetch("/api/chats").then((x) => x.json()));
  const jid = chats.find((c) => c.name.startsWith(name)).jid;
  const img = (id, text, album = null) => ({ ...message(jid, id, text), kind: "image", media: { type: "image", mimetype: "image/png", fileName: null, size: 9000, seconds: null, ptt: false, waveform: null, album } });
  p.media = { jid, list: [img("IMG-PAISAGEM", "Foto da frente do hotel"), img("IMG-RETRATO", "Placa do carro"), img("IMG-ALBUM-1", "", "ALB-1"), img("IMG-ALBUM-2", "", "ALB-1"), message(jid, `TXT-${seq}`, "Seguem as fotos.")] };
  await openChat(p, name);
  await p.waitForSelector('img[data-media-id="IMG-ALBUM-2"]');
  await p.locator(".messages").evaluate((el) => { el.scrollTop = el.scrollHeight; });
  // `decode()` de miniatura fora da tela (conversa reaberta em outra posição) pode nunca resolver: espera no máximo 2 s.
  await p.evaluate(() => Promise.race([Promise.all([...document.querySelectorAll("img[data-media-id]")].map((i) => i.decode().catch(() => undefined))), new Promise((ok) => setTimeout(ok, 2000))]));
  await p.locator(".messages").evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await esperaFicha(p, "fast");
  return jid;
}

// Abre a mídia `id` clicando na miniatura. O voo é lido na própria curva no primeiro quadro em que existe
// (`curva`: retângulo da imagem grande de 8 em 8 ms); `frames` são os quadros que a máquina der, incluindo o
// reajuste do voo quando a tira de miniaturas chega.
const openViewer = (p, id) => p.evaluate(({ id, max }) => new Promise((done) => {
  const thumb = document.querySelector(`img[data-media-id="${id}"]`);
  thumb.scrollIntoView({ block: "center", behavior: "instant" });
  const t = thumb.getBoundingClientRect();
  const frames = [];
  let curva = null;
  let vivas = [];
  const t0 = performance.now();
  // Como o clique do mouse: o botão recebe o foco e depois o clique.
  const btn = thumb.closest("button") ?? thumb;
  btn.focus();
  btn.click();
  const step = () => {
    const box = document.querySelector(".viewer-shell .zoomable");
    const img = box?.querySelector("img");
    if (img && getComputedStyle(img).visibility === "visible" && img.getBoundingClientRect().width) {
      const ler = () => { const r = img.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; };
      const a = box.getAnimations()[0];
      const info = { anim: !!a && a.playState === "running", fichas: a ? window.__fichas(a) : [], props: a ? window.__props(a) : [] };
      if (a && !curva) {
        vivas = window.__anims(".viewer-shell");
        curva = window.__curva(box, ler).map((r) => ({ ...r, ...info }));
      }
      frames.push({ t: performance.now() - t0, ...ler(), ...info, clip: getComputedStyle(box).clipPath, tf: getComputedStyle(box).transform });
    }
    const passou = performance.now() - t0;
    if (passou < max || (!curva && passou < 5000)) requestAnimationFrame(later);
    else done({ thumb: { x: t.x, y: t.y, w: t.width, h: t.height }, frames, curva: curva ?? [], anims: vivas });
  };
  // Mede depois da pintura do quadro (o ResizeObserver do visualizador corrige o voo entre o rAF e a pintura).
  const later = () => setTimeout(step, 0);
  requestAnimationFrame(later);
}), { id, max: MOTION.move.duration + FOLGA });

// Fecha com Esc e acompanha até o visualizador sair do DOM; `extra` repete Esc e clique durante a saída.
// `end`: onde o voo de volta pousa, lido adiantando a animação e devolvendo.
async function closeViewer(p, extra = false) {
  await watchExit(p, ".viewer-shell", { voo: ".zoomable", esc: extra, clique: extra ? ".viewer-shell__close" : null });
  await p.keyboard.press("Escape");
  const r = await exitResult(p);
  return { ...r, end: r.fim };
}

const near = (a, b, tol) => Math.abs(a.x - b.x) <= tol && Math.abs(a.y - b.y) <= tol && Math.abs(a.w - b.w) <= tol && Math.abs(a.h - b.h) <= tol;

/** Mensagem recebida que o servidor fingido também guarda: sem isso ela some na releitura ao reabrir a conversa. */
const recebida = (p, jid, text) => { const m = message(jid, `IN-${seq}`, text); p.sent.push(m); return m; };
const receive = (p, jid, text) => p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:message", { detail: m })), recebida(p, jid, text));
const anims = (p, selector) => p.evaluate((s) => window.__anims(s), selector ?? null);
const atBottom = (p) => p.evaluate(() => { const el = document.querySelector(".messages"); return el.scrollHeight - el.scrollTop - el.clientHeight < 2; });

const ALLOWED = ["transform", "opacity", "clipPath", "filter"];

/**
 * `flagra(p, sel, texto?)`: espera começar uma animação em `sel` (dentro da mensagem com `texto`, se houver) e devolve,
 * para cada elemento animado, a ficha, o atraso e como ele está no começo, no meio e no fim da animação. Os três instantes são lidos
 * adiantando a animação e devolvendo: não dependem de quantos quadros a máquina dá. Lista vazia: nada animou em `ms`.
 */
const flagra = (p, sel, texto = null, ms = 2500) => p.evaluate(({ sel, texto, ms }) => new Promise((done) => {
  const t0 = performance.now();
  const step = () => {
    const els = [...document.querySelectorAll(sel)].filter((el) => !texto || el.closest(".message-row")?.textContent.includes(texto));
    const found = els.flatMap((el) => el.getAnimations().filter((a) => a.playState === "running" && Number(a.effect.getTiming().duration) > 1).slice(0, 1).map((a) => {
      const { duration, delay } = a.effect.getTiming();
      const agora = a.currentTime;
      const em = (t) => {
        a.currentTime = delay + t;
        const cs = getComputedStyle(el);
        const m = new DOMMatrixReadOnly(cs.transform);
        return { escala: +m.a.toFixed(3), y: +m.f.toFixed(1), opacidade: +cs.opacity, desfoque: Number(cs.filter.match(/blur\(([\d.]+)px/)?.[1] ?? 0), clip: cs.clipPath };
      };
      const r = { texto: el.textContent.slice(0, 60), classe: String(el.getAttribute("class")), fichas: window.__fichas(a), atraso: delay, altura: el.offsetHeight, props: window.__props(a), de: em(0), meio: em(duration / 2), ate: em(duration - 0.01) };
      a.currentTime = agora;
      const [ox] = getComputedStyle(el).transformOrigin.split(" ").map(parseFloat);
      return { ...r, lado: ox < 1 ? "esquerda" : Math.abs(ox - el.offsetWidth) < 1 ? "direita" : "meio" };
    }));
    if (found.length || performance.now() - t0 > ms) return done(found);
    requestAnimationFrame(step);
  };
  step();
}), { sel, texto, ms });
const presence = (p, jid, state) => p.evaluate((d) => window.dispatchEvent(new CustomEvent("inbox:presence", { detail: d })), { jid, state, lastSeen: null });
/** Confere a entrada do balão com `texto` pelo `lado` pedido: ponto de partida, desfoque só nele e subida das anteriores. */
async function confereBalao(p, check, texto, lado) {
  const [b] = await flagra(p, ".messages .bubble", texto);
  check(usa(b, "bubble"), "o balão novo usa a ficha bubble", b);
  check(b && Math.abs(b.de.escala - 0.7) < 0.01 && Math.abs(b.de.y - 22) < 0.5 && b.de.opacidade === 0, "o balão nasce em escala .7, 22 px abaixo e transparente", b?.de);
  check(b && b.de.desfoque === 6 && b.meio.desfoque === 0 && b.meio.opacidade === 1, "o desfoque de 6 px some antes da metade", b);
  check(b?.lado === lado, `o balão cresce do canto da ${lado}`, b?.lado);
  const a = await anims(p, ".messages");
  const rows = a.filter((x) => x.el === "div.message-row");
  check(rows.length > 1 && rows.every((x) => usa(x, "move") && x.props.join() === "transform"), "as anteriores sobem com a ficha move, sem desfoque", rows.slice(0, 3));
  check(a.every((x) => x.props.every((k) => ALLOWED.includes(k))), "só transform, opacity, clip-path e filter", a);
}
/** Balões da cascata de abertura, do último para o primeiro da tela. */
const abertura = async (p, ms) => (await flagra(p, ".messages :is(.bubble-wrap, .notice)", null, ms)).reverse();
const confereAbertura = (check, c) => {
  check(c.length > 1 && c.length <= 8, "abrir: cascata em no máximo 8 balões", c.length);
  check(c.every((x, i) => x.atraso === i * STAGGER.bubble), "abrir: do mais novo para o mais antigo, um passo STAGGER.bubble cada", c.map((x) => x.atraso));
  check(c.every((x) => usa(x, "panel") && Math.abs(x.de.escala - 0.9) < 0.01 && Math.abs(x.de.y - 16) < 0.5 && x.de.opacidade === 0), "abrir: cada um de 16 px e escala .9, ficha panel", c[0]);
  check(c.every((x) => !x.props.includes("filter")), "abrir: sem desfoque", c[0]?.props);
};
/** Acompanha a tela por `ms` e devolve o que animou nas mensagens (linha, balão ou aviso). */
async function vigiaMensagens(p, ms) {
  const seen = [];
  for (const end = Date.now() + ms; Date.now() < end; await p.waitForTimeout(25)) seen.push(...(await anims(p, ".message-row")).filter((x) => !/transition|color|opacity|box-shadow/.test(x.nome)));
  return seen;
}

// Cena que quebrou no meio: fecha o que ficou aberto e devolve a janela, para a seguinte não herdar o estrago.
async function recompoe(p) {
  const aberto = ".viewer-shell, .modal, .drawer, .ctx-menu, [role=menu], .emoji-picker, .reaction-picker, .reactors, #quick-menu, .notes, .profile, .contacts-panel, .reply-bar, .selection-bar, .recording";
  await p.setViewportSize({ width: 1280, height: 800 });
  for (let i = 0; i < 6 && (await p.locator(aberto).count()); i++) { await p.keyboard.press("Escape"); await p.waitForTimeout(MOTION.exit.duration + FOLGA); }
  await p.evaluate(() => { document.querySelector(".app")?.classList.remove("app--call"); document.querySelectorAll(".toast button[aria-label='Fechar aviso']").forEach((b) => b.click()); });
  const campo = p.locator(".composer textarea");
  if ((await campo.count()) && (await campo.inputValue())) await campo.fill("");
}

// `info: true`: os quadros são só relatados (montar uma conversa longa custa um quadro maior e não é animação).
// `principal: true`: roda também nos estilos Minimalista e Vidro.
// Sem página (`p`), a cena é de uma parte que esta passada não roda (FATIA).
async function scene(p, name, fn, { info = false, principal = false } = {}) {
  if (!p || (!full && !principal)) return;
  const checks = [];
  const check = (ok, text, extra, prazo = false) => { checks.push({ ok: !!ok, text, ...(extra === undefined ? {} : { extra }), ...(prazo ? { prazo } : {}) }); if (!ok) failed++; };
  // `check.aoSair(fn)`: o que a cena muda (rota, tamanho da janela, estilo) volta no fim, mesmo se ela quebrar.
  const desfazer = [];
  check.aoSair = (f) => desfazer.push(f);
  await p.evaluate(() => window.__framesStart());
  let error = null;
  try {
    await fn(check);
  } catch (e) {
    error = String(e).slice(0, 300);
    failed++;
  } finally {
    for (const f of desfazer.reverse()) await f().catch((e) => check(false, "limpeza da cena", String(e).slice(0, 200)));
    if (error) await recompoe(p).catch((e) => check(false, "recompor a tela depois do erro", String(e).slice(0, 200)));
  }
  await p.waitForTimeout(60); // o navegador entrega a medida de quadro longo um instante depois
  const sample = await p.evaluate(() => window.__framesStop());
  const frames = sample.list.sort((a, b) => a - b);
  const stat = { n: frames.length, max: Math.round(frames.at(-1) ?? 0), p95: Math.round(frames[Math.floor(frames.length * 0.95)] ?? 0), ...(sample.lentos.length ? { lentos: sample.lentos } : {}) };
  if (stat.max > TRAVADO) {
    for (const c of checks.filter((c) => c.prazo && !c.ok)) {
      Object.assign(c, { ok: true, relatado: true });
      failed--;
      console.log(`         fora do prazo (só relatado: quadro de ${stat.max} ms na cena): ${c.text} (${JSON.stringify(c.extra)?.slice(0, 200)})`);
    }
  }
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
// Liga, dentro da página, o acompanhamento da saída do elemento `sel`: se ficou no DOM com `data-closing`, quais
// propriedades animaram, a curva da saída e quanto tempo levou para sair. Chame antes da tecla ou do clique.
// Tudo é lido no instante em que aparece o `data-closing` (e nos quadros que houver): não precisa que um quadro
// caia dentro dos 170 ms. `gone` conta desde a tecla ou o clique; `dur`, desde o `data-closing`; os dois acabam na
// mutação que tira o elemento do DOM.
// `transicao`: a saída é uma transição do próprio `sel` (os avisos), não um keyframe. `esc` e `clique`: repete o
// Esc (ou clica) durante a saída. `voo`: onde a imagem pousa (visualizador). `texto`: o que um filho mostrava.
// `caixa`: onde o elemento estava quando começou a sair.
const watchExit = (p, sel, { transicao = false, esc = false, clique = null, voo = null, texto = null, caixa = false, campo = null } = {}) => p.evaluate(({ sel, transicao, esc, clique, voo, texto, caixa, campo }) => {
  window.__exit = new Promise((done) => {
    const t0 = performance.now();
    const seen = { closing: false, anims: 0, foraDaFicha: [], hit: null, focus: null, curva: [], fim: null, texto: null, caixa: null, campo: null, lista: [] };
    const props = new Set();
    let inputAt, closingAt, acabou = false;
    for (const type of ["keydown", "pointerdown", "click"]) addEventListener(type, () => { inputAt ??= performance.now(); }, { capture: true, once: true });
    const fim = (gone) => {
      if (acabou) return;
      acabou = true;
      observer.disconnect();
      done({ ...seen, gone: gone === null ? null : gone - (inputAt ?? t0), dur: gone === null || closingAt === undefined ? null : gone - closingAt, props: [...props] });
    };
    const saindo = (el) => !!(el.closest("[data-closing]") || el.querySelector("[data-closing]"));
    const olha = () => {
      if (acabou) return;
      const el = document.querySelector(sel);
      if (!el) return fim(performance.now());
      const estreia = !seen.closing && saindo(el);
      if (estreia) { closingAt = performance.now(); seen.closing = true; }
      for (const a of window.__anims(sel)) {
        if (!a.css && !(transicao && a.transicao && a.proprio)) continue;
        seen.anims++;
        seen.lista.push(a);
        a.props.forEach((k) => props.add(k));
        if (seen.closing && !a.fichas.includes("exit")) seen.foraDaFicha.push({ el: a.el, nome: a.nome, ms: a.ms });
      }
      if (!seen.closing) return;
      // Onde está o foco durante a saída (vale a última leitura antes de sair do DOM).
      const ativo = document.activeElement;
      seen.focus = { solto: !ativo || ativo === document.body, dentro: !!ativo && el.contains(ativo), tag: ativo?.tagName?.toLowerCase() };
      if (texto) seen.texto ??= el.querySelector(texto)?.textContent ?? null;
      // Onde quem sai está, sem o `transform` da saída. Lido aqui, depois de marcar o começo dela: forçar o
      // layout num observador à parte, antes deste, encurtava a duração medida.
      if (caixa && !seen.caixa) { const o = el.offsetParent; const base = o.getBoundingClientRect(); seen.caixa = { x: el.offsetLeft + base.x + o.clientLeft, y: el.offsetTop + base.y + o.clientTop, w: el.offsetWidth, h: el.offsetHeight }; }
      const box = voo && el.querySelector(voo);
      const a = box && box.getAnimations()[0];
      if (a && !seen.fim && box.querySelector("img")) {
        const agora = a.currentTime;
        a.currentTime = Number(a.effect.getTiming().duration) - 0.01;
        const r = box.querySelector("img").getBoundingClientRect();
        a.currentTime = agora;
        seen.fim = { x: r.x, y: r.y, w: r.width, h: r.height, props: window.__props(a), fichas: window.__fichas(a) };
      }
      if (!seen.curva.length) seen.curva = window.__curva(el);
      if (estreia) {
        // Depois dos efeitos do React, ainda antes do temporizador que tira o elemento.
        window.__st0(() => {
          olha();
          // Quem está embaixo do centro do painel que sai: o painel não pode receber o clique.
          const agora = document.querySelector(sel);
          if (agora && !seen.hit) {
            const r = agora.getBoundingClientRect();
            const top = document.elementFromPoint(Math.min(innerWidth - 2, r.x + r.width / 2), Math.min(innerHeight - 2, r.y + r.height / 2));
            seen.hit = { dentro: !!top && agora.contains(top), tag: top?.tagName?.toLowerCase() };
          }
          // O campo que volta no lugar de quem sai: já na tela e alcançável pelo clique.
          if (campo) {
            const t = document.querySelector(campo);
            const r = t?.getBoundingClientRect();
            seen.campo = !!r && r.width > 0 && !t.disabled && !t.closest("[inert]") && document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2) === t;
          }
          if (esc) (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", bubbles: true, cancelable: true }));
          if (clique) document.querySelector(clique)?.click();
        }, 0);
      }
    };
    // Só olha quando o elemento sumiu ou a saída começou: varrer as animações a cada mutação atrasava a página.
    const observer = new MutationObserver(() => {
      const el = document.querySelector(sel);
      if (!el || seen.closing || saindo(el)) olha();
    });
    observer.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["data-closing"] });
    const step = () => {
      olha();
      if (acabou) return;
      if (performance.now() - t0 > 5000) return fim(null);
      requestAnimationFrame(step);
    };
    requestAnimationFrame(step);
  });
}, { sel, transicao, esc, clique, voo, texto, caixa, campo });
const exitResult = (p) => p.evaluate(() => window.__exit);
// Saiu no tempo da ficha `exit`: nem antes (sumiu de uma vez) nem muito depois.
const saiuNaFicha = (ms) => ms !== null && ms >= MOTION.exit.duration - FRAME_MAX && ms <= MOTION.exit.duration + FOLGA;

// Fecha `sel` com `how` (função que dispara o fechamento) e confere o que o cenário 8 pede.
// `below` confere que um segundo Esc não fechou o que está por baixo; `focus` que o foco voltou ao botão.
async function exitChecks(p, check, nome, sel, how, { below, focus, transicao, texto, caixa, campo } = {}) {
  // A entrada tem de ter assentado: o Playwright só clica em botão parado e essa espera contaria como saída.
  await esperaAnims(p, sel);
  await p.evaluate((n) => window.__mark(`sair: ${n}`), nome);
  // Durante a saída: mais um Esc (disparado dentro da página, para não chegar depois de o painel já ter saído).
  await watchExit(p, sel, { transicao, texto, caixa, campo, esc: true });
  await how();
  const r = await exitResult(p);
  check(r.closing, `${nome}: continua no DOM com data-closing durante a saída`, r);
  check(r.anims > 0 && (r.props.includes("opacity") || r.props.includes("transform")), `${nome}: animação de opacity/transform em curso`, r);
  check(r.props.every((k) => ALLOWED.includes(k)), `${nome}: só transform, opacity, clip-path e filter`, r.props);
  check(r.foraDaFicha.length === 0, `${nome}: a saída é a ficha exit (duração e curva)`, r.foraDaFicha.slice(0, 3));
  noPrazo(check, saiuNaFicha(r.dur), `${nome}: sai do DOM no tempo da ficha exit, com folga (e não some de uma vez)`, r.dur);
  check(r.hit && !r.hit.dentro, `${nome}: o clique no meio do painel não o alcança durante a saída`, r.hit);
  if (below) check(await below(), `${nome}: Esc repetido não fechou o que está por baixo`);
  if (focus) {
    check(r.focus && !r.focus.solto && !r.focus.dentro, `${nome}: o foco já tinha voltado durante a saída (teclado não fica sem dono)`, r.focus);
    check(await ate(focus), `${nome}: o foco voltou para o botão que abriu`);
  }
  return r;
}
const chatOpen = (p) => async () => (await p.locator(".message-row").count()) > 0 && (await p.locator(".chat-pane").count()) > 0;
// Deixa a abertura fora da medida de quadros.
const settle = async (p, sel) => { await esperaAnims(p, sel); await p.waitForTimeout(FOLGA); await p.evaluate(() => window.__framesStart()); };
const focusIs = (p, selector) => async () => p.evaluate((s) => document.activeElement === document.querySelector(s), selector);
const swallowToast = (p) => p.evaluate(() => document.querySelectorAll(".toast").forEach((t) => t.querySelector("button[aria-label='Fechar aviso']")?.click()));
const exitScene = (nome, fn, options) => scene(p, `8 saídas animadas · ${nome}`, fn, options);

// ---------- conversa e lista, com animações ligadas ----------
// Com FATIA=reduzido esta parte não abre página: as cenas daqui são puladas, mas as funções que elas definem
// continuam valendo para as cenas reduzidas do fim. Preparo solto entre cenas fica sempre dentro de `if (p)`.
let p = comMovimento ? await open("animacoes") : null;
let jid = p && await openChat(p, "Mariana");
if (p) await esperaFicha(p, "bubble");

// No Minimalista todas as mensagens ficam à esquerda, as minhas também.
const meuLado = uiStyle === "minimal" ? "esquerda" : "direita";

await scene(p, "2 receber no fim", async (check) => {
  const status = ".chat-pane__name .hint";
  await p.evaluate((s) => { window.__status = window.__quando(() => (document.querySelector(s)?.textContent === "online" ? window.__anims(s) : null)); }, status);
  await presence(p, jid, "available");
  const primeiro = await p.evaluate(() => window.__status);
  check(primeiro && primeiro.length === 0 && (await flagra(p, status, null, 150)).length === 0, "o primeiro status depois de abrir aparece parado", primeiro);
  await presence(p, jid, "composing");
  const [s] = await flagra(p, status);
  check(s?.texto === "digitando…" && usa(s, "fast") && s.de.y === 6 && s.de.desfoque === 4 && s.ate.desfoque === 0, "digitando… entra subindo 6 px, com desfoque que some (ficha fast)", s);
  await esperaFicha(p, "fast");
  await presence(p, jid, "composing");
  await p.waitForFunction((s) => document.querySelector(s)?.textContent === "digitando…", status);
  check((await flagra(p, status, null, 150)).length === 0, "aviso repetido de digitando não anima de novo");
  await presence(p, jid, "available");
  check((await flagra(p, status))[0]?.texto === "online", "a volta para online também troca animada");
  await receive(p, jid, "Perfeito, pode confirmar o carro para as 07:30.");
  await confereBalao(p, check, "pode confirmar o carro para as 07:30", "esquerda");
  await esperaFicha(p, "bubble");
  check(await atBottom(p), "a conversa termina rolada no fim");
  check((await anims(p, ".messages")).length === 0, "nenhuma animação sobrando");
}, { principal: true });

await scene(p, "1 enviar", async (check) => {
  const texto = "Motorista e placa seguem";
  await p.locator("textarea").first().fill(`Confirmado! ${texto} até as 18h.`);
  await p.keyboard.press("Enter");
  await confereBalao(p, check, texto, meuLado);
  // A confirmação troca o balão provisório pelo real no meio da entrada: ela segue de onde estava.
  const troca = await p.evaluate(({ texto, max }) => new Promise((done) => {
    const t0 = performance.now();
    const step = () => {
      const row = [...document.querySelectorAll(".message-row[data-message-id^='REAL-']")].find((r) => r.textContent.includes(texto));
      if (row) return done({ passou: performance.now() - t0, em: row.querySelector(".bubble").getAnimations().map((a) => Math.round(a.currentTime)) });
      if (performance.now() - t0 > max) return done(null);
      requestAnimationFrame(step);
    };
    step();
  }), { texto, max: 3000 });
  check(troca && (troca.em.length === 1 ? troca.em[0] > 150 : troca.passou > MOTION.bubble.duration - FOLGA), "a confirmação do envio não corta nem repete a entrada", troca);
  const [t] = await flagra(p, ".bubble__ack", texto);
  check(usa(t, "detail") && t.props.includes("clipPath") && t.de.clip.includes("100%") && !t.ate.clip.includes("100%"), "o tique se revela da esquerda para a direita (ficha detail)", t);
  check(t?.de.escala === 0.5 && t.ate.escala === 1, "o tique cresce com quique", t);
  await p.waitForTimeout(1500);
  check(await atBottom(p), "a conversa termina rolada no fim");
  check((await p.locator(".bubble", { hasText: texto }).count()) === 1, "um balão só, sem duplicar");
  await esperaAnims(p, ".messages");
}, { principal: true });

await scene(p, "6 rajada de 10 mensagens em 1 s", async (check) => {
  // A cada chegada, onde uma linha antiga está na tela logo antes e logo depois de a mensagem entrar. Montar leva
  // alguns quadros e a subida anterior segue nesse meio tempo: a linha pode ter andado até o que faltava dela, não mais.
  const chegadas = [];
  let botao = 0;
  for (let i = 1; i <= 10; i++) {
    chegadas.push(await p.evaluate((m) => new Promise((done) => {
      const rows = document.querySelectorAll(".message-row");
      const row = rows[rows.length - 1];
      const [a] = row.getAnimations();
      if (a && typeof a.startTime === "number") a.currentTime = performance.now() - a.startTime;
      const antes = row.getBoundingClientRect().top;
      const faltava = new DOMMatrixReadOnly(getComputedStyle(row).transform).m42;
      const o = new MutationObserver(() => { if (document.querySelector(`[data-message-id="${m.id}"]`)) { o.disconnect(); done({ andou: Math.round(antes - row.getBoundingClientRect().top), faltava: Math.round(faltava) }); } });
      o.observe(document.querySelector(".messages"), { childList: true });
      window.dispatchEvent(new CustomEvent("inbox:message", { detail: m }));
    }), recebida(p, jid, `Mensagem em sequência ${i}`)));
    botao += await p.locator(".jump-end").count();
    await p.waitForTimeout(100);
  }
  await esperaFicha(p, "bubble");
  check(chegadas.every((c) => c.andou >= -3 && c.andou <= Math.max(0, c.faltava) + 3), "nenhum salto: cada chegada parte de onde a anterior estava", chegadas);
  const falta = await p.locator(".messages").evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight);
  check(falta < 2, "a conversa termina rolada no fim", falta);
  check(botao === 0, "o botão de ir ao fim não aparece durante a rajada");
  check((await anims(p, ".messages")).length === 0, "nenhuma animação sobrando");
  check((await p.locator(".bubble", { hasText: "Mensagem em sequência" }).count()) === 10, "as 10 mensagens na tela");
});

await scene(p, "3 receber com a conversa rolada para cima", async (check) => {
  await p.locator(".messages").evaluate((el) => { el.scrollTop = el.scrollHeight - el.clientHeight - 1200; });
  const [botao] = await flagra(p, ".jump-end");
  check(usa(botao, "fast") && botao.de.opacidade === 0, "o botão de ir ao fim entra com a ficha fast", botao);
  await esperaFicha(p, "fast");
  const before = await p.locator(".messages").evaluate((el) => el.scrollTop);
  const largura = () => p.locator(".jump-end").evaluate((el) => el.offsetWidth);
  const antes = await largura();
  await receive(p, jid, "Só mais uma coisa: ele prefere água sem gás.");
  const parado = await vigiaMensagens(p, 150);
  check(parado.length === 0, "nenhuma linha nem balão anima", parado.slice(0, 5));
  await esperaFicha(p, "detail");
  const contador = () => p.locator(".jump-end .count").textContent().catch(() => "");
  check((await contador()).trim() === "1", "o botão de ir ao fim mostra 1 nova", await contador());
  await receive(p, jid, "E que o carro tenha espaço para três malas.");
  const roda = await flagra(p, ".jump-end .rolling-count__value");
  const novo = roda.find((x) => x.texto === "2");
  const velho = roda.find((x) => x.texto === "1");
  check(roda.length === 2 && usa(novo, "detail") && novo.de.y === novo.altura && novo.ate.y === 0, "o 2 entra por baixo do recorte (ficha detail)", roda);
  check(usa(velho, "detail") && velho.de.y === 0 && Math.abs(velho.ate.y + velho.altura) < 0.5, "o 1 sobe e sai junto, na mesma mola", velho);
  check((await p.locator(".jump-end .count").evaluate((el) => getComputedStyle(el).overflow)) === "hidden", "a troca acontece dentro do recorte do selo");
  check((await largura()) === antes, "o botão não muda de largura");
  await esperaFicha(p, "detail");
  check((await contador()).trim() === "2", "só o número novo fica", await contador());
  check((await p.locator(".messages").evaluate((el) => el.scrollTop)) === before, "a posição de leitura não se move");
  await p.locator(".jump-end").click();
  await esperaFicha(p, "move");
});

await scene(p, "4 abrir outra conversa", async (check) => {
  await openChat(p, "Carlos");
  confereAbertura(check, await abertura(p));
  await esperaFicha(p, "panel", 8);
  check((await anims(p, ".messages")).length === 0, "nenhuma animação sobrando");
  // Sequência rápida: a primeira ainda anima, a segunda (menos de 600 ms depois) não.
  // Só pessoas: sem WhatsApp, abrir um grupo falha ao ler os participantes. Mariana é a da cena seguinte.
  const nomes = (await p.evaluate(() => fetch("/api/chats").then((x) => x.json()))).filter((c) => !c.isGroup && !/^(Mariana|Carlos)/.test(c.name)).map((c) => c.name);
  const rapida = await p.evaluate((nomes) => new Promise((done) => {
    const vivos = () => document.querySelectorAll(".message-row").length && [...document.querySelectorAll(".message-row, .message-row *")].flatMap((el) => el.getAnimations()).filter((a) => !(a instanceof CSSTransition) && a.playState === "running").length;
    const itens = [...document.querySelectorAll(".chat-item")].filter((x) => nomes.includes(x.querySelector(".chat-item__name").textContent));
    const alvo = itens[1];
    const primeiro = performance.now();
    itens[0].click();
    setTimeout(() => {
      const nome = alvo.querySelector(".chat-item__name").textContent;
      const intervalo = Math.round(performance.now() - primeiro);
      alvo.click();
      const t0 = performance.now();
      let max = 0, viu = false;
      const step = () => {
        if (document.querySelector(".chat-pane__name .heading-card")?.textContent === nome) { const n = vivos(); viu ||= document.querySelectorAll(".message-row").length > 0; max = Math.max(max, n); }
        if (performance.now() - t0 < 500) requestAnimationFrame(step); else done({ max, viu, nome, intervalo });
      };
      requestAnimationFrame(step);
    }, 200);
  }), nomes);
  // Máquina presa: se o segundo clique saiu depois dos 600 ms, a premissa não valeu.
  if (rapida.intervalo < 550) check(rapida.viu && rapida.max === 0, "abrir outra em menos de 600 ms não anima nada", rapida);
  else noPrazo(check, rapida.viu && rapida.max === 0, "abrir outra em menos de 600 ms não anima nada", rapida);
  await esperaFicha(p, "bubble");
}, { principal: true });

await scene(p, "4b reabrir a conversa longa (quadros só relatados)", async (check) => {
  jid = await openChat(p, "Mariana");
  confereAbertura(check, await abertura(p));
  await esperaFicha(p, "panel", 8);
  check(await atBottom(p), "a conversa abre rolada no fim");
  // Ressincronizar e carregar anteriores não animam.
  await p.evaluate(() => window.dispatchEvent(new CustomEvent("inbox:resync")));
  const sinc = await vigiaMensagens(p, 300);
  check(sinc.length === 0, "ressincronizar não anima", sinc.slice(0, 3));
  const linhas = await p.locator(".message-row").count();
  await p.locator(".messages").evaluate((el) => { el.scrollTop = 300; });
  const mais = await vigiaMensagens(p, 700);
  const depois = await p.locator(".message-row").count();
  check(depois > linhas, "carregou mensagens anteriores", { linhas, depois });
  check(mais.length === 0, "carregar anteriores não anima", mais.slice(0, 3));
  await p.locator(".messages").evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await esperaFicha(p, "fast");
}, { info: true, principal: true });

// Entrega a mensagem com os deslizes em curso quase parados e mede cada linha antes e logo depois do
// desenho: se a nova animação parte de onde a linha estava, ninguém salta.
const chegaNoMeio = (p, data) => p.evaluate((data) => new Promise((done) => {
  const rows = () => [...document.querySelectorAll(".chat-list > .chat-row")];
  const tops = () => Object.fromEntries(rows().map((r) => [r.dataset.dropJid, r.getBoundingClientRect().top]));
  const correndo = rows().flatMap((r) => r.getAnimations());
  for (const a of correndo) a.updatePlaybackRate(0.001);
  requestAnimationFrame(() => requestAnimationFrame(() => {
    const ordem = () => rows().map((r) => r.dataset.dropJid).join();
    const antes = tops();
    const era = ordem();
    const observer = new MutationObserver(() => {
      if (ordem() === era) return;
      observer.disconnect();
      const depois = tops();
      const salto = Math.max(0, ...Object.keys(antes).filter((k) => k in depois).map((k) => Math.abs(depois[k] - antes[k])));
      for (const a of correndo) a.updatePlaybackRate(1);
      done({ salto: +salto.toFixed(1), correndo: correndo.length });
    });
    observer.observe(document.querySelector(".chat-list"), { childList: true });
    window.__sse.message(data);
  }));
}), data);

await scene(p, "5 mensagem em outra conversa", async (check) => {
  const chats = await p.evaluate(() => fetch("/api/chats").then((x) => x.json()));
  const names = () => p.locator(".chat-list .chat-item__name").evaluateAll((els) => els.map((e) => e.textContent));
  const before = await names();
  const target = chats.find((c) => c.name === before[4]) ?? chats.find((c) => c.name === before.at(-1));
  const outra = chats.find((c) => c.name === before[5]) ?? chats.find((c) => c.name === before[3]);
  const linha = `.chat-row[data-drop-jid="${target.jid}"]`;
  const selo = `${linha} .count`;
  const texto = () => p.locator(`${selo} .rolling-count__value:not(.rolling-count__value--old)`).textContent();
  const naLista = async () => (await anims(p, ".chat-list"));
  // Só as linhas `li.chat-row` (as transições de hover de background-color e opacity em app.css são antigas e legítimas).
  const rowAnims = async () => (await naLista()).filter((x) => x.el.startsWith("li.chat-row"));
  const selos = async () => (await naLista()).filter((x) => x.el === "span.rolling-count");
  const numeros = async () => (await naLista()).filter((x) => x.el === "span.rolling-count__value");

  // 0 → 1 numa linha já montada: o selo entra com quique, sem rolar.
  await p.evaluate((c) => window.__sse.chat(c), { ...target, unread: 0, markedUnread: false });
  await esperaFicha(p, "detail");
  // Lê a lista no instante em que `pronto` (expressão sobre o texto do selo e da linha) passa a valer.
  const noEvento = async (envia, pronto, arg) => {
    await p.evaluate(({ selo, linha, pronto, arg }) => {
      window.__lista = window.__quando(() => {
        const s = document.querySelector(selo);
        const anims = window.__anims(".chat-list");
        const ok = pronto === "selo" ? anims.some((x) => x.el === "span.rolling-count")
          : pronto === "subiu" ? anims.some((x) => x.el.startsWith("li.chat-row")) && anims.some((x) => x.el === "span.rolling-count__value")
          : document.querySelector(linha)?.textContent.includes(arg);
        return ok ? { anims, texto: s?.querySelector(".rolling-count__value:not(.rolling-count__value--old)")?.textContent, velho: s?.querySelector(".rolling-count__value--old")?.textContent ?? null, nomes: [...document.querySelectorAll(".chat-list .chat-item__name")].map((e) => e.textContent) } : null;
      });
    }, { selo, linha, pronto, arg });
    await envia();
    return (await p.evaluate(() => window.__lista)) ?? { anims: [], texto: undefined, velho: null, nomes: [] };
  };
  const zero = await noEvento(() => p.evaluate((c) => window.__sse.chat(c), { ...target, unread: 1 }), "selo");
  const entra = zero.anims.filter((x) => x.el === "span.rolling-count");
  check(entra.length === 1 && entra[0].props.includes("transform") && usa(entra[0], "detail") && !zero.anims.some((x) => x.el === "span.rolling-count__value"), "o selo que aparece entra com quique (ficha detail), sem rolar", entra);
  await esperaFicha(p, "detail");

  const m = message(target.jid, `LIST-${seq}`, "Bom dia, tudo certo para amanhã?");
  const subiu = await noEvento(() => p.evaluate(({ m, chat }) => window.__sse.message({ message: m, chat }), { m, chat: { ...target, lastAt: m.at, lastText: m.text, lastFromMe: false, unread: 2 } }), "subiu");
  const after = subiu.nomes;
  check(after.indexOf(target.name) < before.indexOf(target.name), "a conversa subiu na lista", { de: before.indexOf(target.name), para: after.indexOf(target.name) });
  const a = subiu.anims.filter((x) => x.el.startsWith("li.chat-row"));
  check(a.some((x) => x.props.includes("transform")), "as linhas deslizam até o lugar novo", a);
  check(a.every((x) => x.props.every((k) => ALLOWED.includes(k))), "só transform, opacity, clip-path e filter", a);
  check(a.every((x) => usa(x, "move")), "as linhas deslizam com a ficha move", a);
  const n = subiu.anims.filter((x) => x.el === "span.rolling-count__value");
  check(n.length === 2 && n.every((x) => x.props.join() === "transform" && usa(x, "detail")), "o contador rola de 1 para 2 (antigo e novo, ficha detail)", n);
  check(subiu.texto === "2" && subiu.velho === "1", "sai o 1 e entra o 2", { texto: subiu.texto, velho: subiu.velho });
  const q = subiu.anims.filter((x) => x.el === "span.rolling-count");
  check(q.length === 1 && usa(q[0], "detail"), "o selo quica junto (ficha detail)", q);

  // Segunda mensagem, em outra conversa, no meio do deslize.
  const m2 = message(outra.jid, `LIST-${seq}`, "E o comprovante, chegou?");
  const meio = await chegaNoMeio(p, { message: m2, chat: { ...outra, lastAt: m2.at, lastText: m2.text, lastFromMe: false, unread: 1 } });
  check(meio.correndo > 0 && meio.salto <= 1.5, "segunda mensagem no meio do deslize: cada linha continua de onde estava", meio);
  const a2 = await rowAnims();
  check(a2.length > 0 && a2.every((x) => usa(x, "move")), "e segue com a ficha move", a2);
  await esperaFicha(p, "detail");
  check((await rowAnims()).length === 0 && (await numeros()).length === 0 && (await selos()).length === 0, "nenhuma animação sobrando", await naLista());
  check((await p.locator(`${selo} .rolling-count__value--old`).count()) === 0, "o número antigo saiu do DOM");

  // 99 → "99+" rola; de 100 para 101 o texto é o mesmo e nada anima.
  await p.evaluate((c) => window.__sse.chat(c), { ...target, lastAt: m.at, unread: 99 });
  await esperaFicha(p, "detail");
  await p.evaluate((c) => window.__sse.chat(c), { ...target, lastAt: m.at, unread: 100 });
  await p.waitForFunction((s) => document.querySelector(s)?.textContent.startsWith("99+"), selo);
  check((await texto()) === "99+" && (await numeros()).length === 2, "de 99 para 99+ rola");
  await esperaFicha(p, "detail");
  // O selo não muda de texto: a prévia nova na mesma linha prova que o evento foi aplicado.
  const prova = "Prova do 101";
  const cem = await noEvento(() => p.evaluate((c) => window.__sse.chat(c), { ...target, lastAt: m.at, lastText: prova, unread: 101 }), "previa", prova);
  check(cem.texto === "99+" && !cem.anims.some((x) => /^span\.rolling-count/.test(x.el)), "de 100 para 101 nada anima", cem);
  await p.evaluate((c) => window.__sse.chat(c), { ...target, lastAt: m.at, unread: 0 });
  await sumiu(p, selo);
  check((await p.locator(selo).count()) === 0, "contador zerado: o selo some");
}, { principal: true });

await scene(p, "5b trocar de aba e buscar não anima a lista", async (check) => {
  const rowAnims = async () => (await anims(p, ".chat-list")).filter((x) => x.el.startsWith("li.chat-row"));
  const seen = [];
  const watch = async () => { for (let i = 0; i < 6; i++) { seen.push(...(await rowAnims())); await p.waitForTimeout(40); } };
  const nomes = () => p.locator(".chat-list .chat-item__name").allTextContents().then((l) => l.join());
  const inicio = await nomes();
  await p.locator("[role=tab]").nth(1).click();
  await watch();
  const outraAba = await nomes();
  await p.locator("[role=tab]").nth(0).click();
  await watch();
  await p.getByLabel("Buscar conversa").fill("Ma");
  await watch();
  const busca = await nomes();
  await p.getByLabel("Buscar conversa").fill("");
  await watch();
  check(outraAba !== inicio && busca !== inicio, "a lista mudou ao trocar de aba e ao buscar", { inicio, outraAba, busca });
  check(seen.length === 0, "nenhuma linha anima ao trocar de aba ou buscar", seen.slice(0, 5));
});

// ---------- abas (C11) ----------
const LISTA = ".list-pane__status-tabs";
const CONFIG = ".settings-tabs";
const retangulos = (p, list) => p.evaluate((list) => {
  const caixa = (el) => { if (!el || getComputedStyle(el).display === "none") return null; const r = el.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; };
  const ind = document.querySelector(`${list} > .tab-indicator`);
  const tab = document.querySelector(`${list} > [role=tab][aria-selected=true]`);
  // Camada de rótulos (abas da lista no Clássico): o retângulo que o recorte deixa ver.
  const camada = document.querySelector(`${list} > .tab-indicator__labels`);
  let recorte = null;
  if (camada && getComputedStyle(camada).display !== "none") {
    const [t, r = t, b = t, l = r] = getComputedStyle(camada).clipPath.split("round")[0].match(/-?[\d.]+(?=px)/g).map(Number);
    const base = camada.getBoundingClientRect();
    recorte = { x: base.x + l, y: base.y + t, w: base.width - l - r, h: base.height - t - b };
  }
  return { recorte, estilo: ind?.getAttribute("style"), lista: caixa(ind?.parentElement), rolagem: [ind?.parentElement.scrollLeft, ind?.parentElement.scrollTop], indicador: caixa(ind), aba: caixa(tab), transform: ind && getComputedStyle(ind).transform, anims: ind?.getAnimations().length };
}, list);
/** Faz `acao` com o destaque vigiado desde antes: espera ele pousar na aba e diz se pousou sem deslizar nunca. */
async function reposiciona(p, list, acao) {
  await p.evaluate((list) => {
    cancelAnimationFrame(window.__vigiaInd);
    window.__deslizou = 0;
    const step = () => {
      const ind = document.querySelector(`${list} > .tab-indicator`);
      window.__deslizou += ind?.getAnimations().filter((a) => Number(a.effect.getTiming().duration) > 1).length ?? 0;
      window.__vigiaInd = requestAnimationFrame(step);
    };
    step();
  }, list);
  await acao();
  await ate(async () => parado(await retangulos(p, list)));
  await p.evaluate(() => window.__quadro().then(window.__quadro));
  const r = await retangulos(p, list);
  const deslizou = await p.evaluate(() => { cancelAnimationFrame(window.__vigiaInd); return window.__deslizou; });
  return { ok: parado(r) && !deslizou, r: { ...r, deslizou } };
}
// O deslize acabou (em máquina lenta ele começa depois do clique; a ficha sozinha não basta).
const assenta = async (p, list) => { await esperaFicha(p, "fast"); await esperaAnims(p, list); };
const parado = (r) => !!r.indicador && !!r.aba && near(r.indicador, r.aba, 1) && r.transform === "none" && r.anims === 0 && (!r.recorte || near(r.recorte, r.aba, 1));
// Clica na aba e lê o destaque no primeiro quadro do deslize (adiantando a animação e devolvendo).
const trocaAba = (p, list, nome) => p.evaluate(({ list, nome }) => new Promise((done) => {
  const ind = document.querySelector(`${list} > .tab-indicator`);
  const caixa = () => { const r = ind.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; };
  const antes = caixa();
  const tab = [...document.querySelectorAll(`${list} > [role=tab]`)].find((t) => t.textContent.includes(nome));
  tab.click();
  requestAnimationFrame(() => {
    const a = ind.getAnimations()[0];
    if (!a) return done({ antes, primeiro: null, props: [], fichas: [], ficam: document.getAnimations().length });
    const agora = a.currentTime;
    a.currentTime = 0;
    const primeiro = caixa();
    a.currentTime = agora;
    done({ antes, primeiro, props: window.__props(a), fichas: window.__fichas(a) });
  });
}), { list, nome });
// Vai para `primeira` e, com o deslize em curso (quase parado, para medir), clica em `segunda`: compara antes e
// logo depois. Tudo dentro da página: o deslize não acaba enquanto o roteiro pergunta.
const trocaNoMeio = (p, list, primeira, segunda) => p.evaluate(({ list, primeira, segunda }) => new Promise((done) => {
  const ind = document.querySelector(`${list} > .tab-indicator`);
  const caixa = () => { const r = ind.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; };
  const clica = (nome) => [...document.querySelectorAll(`${list} > [role=tab]`)].find((t) => t.textContent.includes(nome)).click();
  clica(primeira);
  requestAnimationFrame(() => {
    const a = ind.getAnimations()[0];
    if (!a) return done(null);
    a.pause();
    a.currentTime = 50;
    a.updatePlaybackRate(0.001);
    a.play();
    requestAnimationFrame(() => requestAnimationFrame(() => {
      const antes = caixa();
      clica(segunda);
      queueMicrotask(() => done({ antes, depois: caixa() }));
    }));
  });
}), { list, primeira, segunda });

async function confereTroca(p, check, list, onde, [de, meio, fim]) {
  // Cada estilo abre numa aba: começa sempre na primeira do roteiro.
  await p.locator(`${list} [role=tab]`, { hasText: de }).click();
  await assenta(p, list);
  check(parado(await retangulos(p, list)), `${onde}: o destaque está sobre a aba escolhida`, await retangulos(p, list));
  const t = await trocaAba(p, list, meio);
  check(t.primeiro && near(t.primeiro, t.antes, 1), `${onde}: o primeiro quadro coincide com a aba anterior`, t);
  check(t.props.join() === "transform" && usa(t, "fast"), `${onde}: desliza só com transform, ficha fast`, t);
  await assenta(p, list);
  check(parado(await retangulos(p, list)), `${onde}: no fim coincide com a aba escolhida, sem transform sobrando`, await retangulos(p, list));
  const m = await trocaNoMeio(p, list, fim, de);
  check(m && near(m.antes, m.depois, 1.5) && !near(m.antes, (await retangulos(p, list)).aba, 4), `${onde}: clicar em outra aba no meio do deslize não salta`, m);
  await assenta(p, list);
  check(parado(await retangulos(p, list)), `${onde}: e termina na última escolhida`, await retangulos(p, list));
}

// Camada de rótulos das abas da lista: visível só no Clássico, com o recorte em cima do destaque. Lê três
// quadros do mesmo deslize adiantando as duas animações juntas.
const recortes = (p, nome) => p.evaluate(({ list, nome }) => new Promise((done) => {
  const ind = document.querySelector(`${list} > .tab-indicator`);
  const camada = document.querySelector(`${list} > .tab-indicator__labels`);
  [...document.querySelectorAll(`${list} > [role=tab]`)].find((t) => t.textContent.includes(nome)).click();
  requestAnimationFrame(() => {
    const anims = [ind, camada].map((el) => el.getAnimations()[0]);
    if (anims.some((a) => !a)) return done({ quadros: [], visivel: getComputedStyle(camada).display !== "none" });
    for (const a of anims) a.pause();
    const quadros = [30, 80, 140, 200].map((ms) => {
      for (const a of anims) a.currentTime = ms;
      // O navegador abrevia `inset()` como um `margin`: expande antes de ler.
      const [t, r = t, , l = r] = getComputedStyle(camada).clipPath.split("round")[0].match(/-?[\d.]+(?=px)/g).map(Number);
      const base = camada.getBoundingClientRect();
      const i = ind.getBoundingClientRect();
      return { ms, esquerda: +(base.x + l - i.x).toFixed(2), direita: +(base.right - r - i.right).toFixed(2), topo: +(base.y + t - i.y).toFixed(2), x: +i.x.toFixed(1) };
    });
    for (const a of anims) a.play();
    done({ quadros, visivel: getComputedStyle(camada).display !== "none", fichas: window.__fichas(anims[1]), props: window.__props(anims[1]) });
  });
}), { list: LISTA, nome });

await scene(p, "11 abas: o destaque desliza (lista e Configurações)", async (check) => {
  await p.evaluate(() => window.__mark("abas da lista"));
  await confereTroca(p, check, LISTA, "lista", ["Abertas", "Todas", "Aguardando"]);

  await p.evaluate(() => window.__mark("recorte dos rótulos"));
  await p.locator(`${LISTA} [role=tab]`, { hasText: "Abertas" }).click();
  await assenta(p, LISTA);
  if (uiStyle === "classic") {
    const r = await recortes(p, "Resolvidas");
    const xs = new Set(r.quadros.map((q) => q.x));
    check(r.visivel && r.quadros.length >= 3 && xs.size >= 3 && r.quadros.every((q) => Math.abs(q.esquerda) <= 1 && Math.abs(q.direita) <= 1 && Math.abs(q.topo) <= 1), "o recorte dos rótulos coincide com o destaque durante o deslize", r);
    check(r.props?.join() === "clipPath" && usa(r, "fast"), "o recorte anima com a ficha fast", r);
  } else {
    check((await p.locator(`${LISTA} > .tab-indicator__labels`).evaluate((el) => getComputedStyle(el).display)) === "none", "a camada de rótulos não aparece neste estilo");
  }
  await assenta(p, LISTA);
  await p.evaluate(() => window.__mark("largura da lista"));
  let largura;
  let r = await reposiciona(p, LISTA, async () => { largura = await p.evaluate(() => { const s = document.documentElement.style; const v = s.getPropertyValue("--inbox-list-w"); s.setProperty("--inbox-list-w", "520px"); return v; }); });
  check.aoSair(() => p.evaluate((v) => document.documentElement.style.setProperty("--inbox-list-w", v), largura));
  check(r.ok, "lista mais larga (rótulos voltam): reposiciona sem animar", r.r);
  r = await reposiciona(p, LISTA, () => p.evaluate((v) => document.documentElement.style.setProperty("--inbox-list-w", v), largura));
  check(r.ok, "lista estreita de novo: reposiciona sem animar", r.r);

  // O seed não tem arquivada: finge uma só na tela.
  const arquivada = (await p.evaluate(() => fetch("/api/chats").then((x) => x.json()))).at(-1);
  await p.evaluate((c) => window.__sse.chat(c), { ...arquivada, archived: true });
  await p.locator(".archived-toggle").click();
  const fora = await retangulos(p, LISTA);
  check(!fora.indicador && !fora.aba, "Arquivadas: nenhuma aba escolhida, sem destaque", fora);
  r = await reposiciona(p, LISTA, () => p.locator(`${LISTA} [role=tab]`).nth(0).click());
  check(r.ok, "voltando das Arquivadas o destaque aparece no lugar, sem deslizar", r.r);
  await p.evaluate((c) => window.__sse.chat(c), arquivada);

  await p.getByLabel("Abrir configurações").click();
  await p.waitForSelector(".drawer__panel--settings");
  await settle(p, ".drawer");
  await p.evaluate(() => window.__mark("abas das Configurações"));
  const nomes = await p.locator(`${CONFIG} [role=tab]`).allInnerTexts();
  await confereTroca(p, check, CONFIG, "Configurações", [nomes[0].trim(), nomes.at(-1).trim(), "Aparência"]);
  // Trocar de estilo só muda espaçamentos (os tamanhos das abas ficam): o destaque acompanha.
  check.aoSair(() => p.evaluate((s) => { document.documentElement.dataset.style = s; }, uiStyle));
  for (const estilo of [uiStyle === "minimal" ? "classic" : "minimal", uiStyle]) {
    r = await reposiciona(p, CONFIG, () => p.evaluate((s) => { document.documentElement.dataset.style = s; }, estilo));
    check(r.ok, `estilo trocado com as Configurações abertas (${estilo}): reposiciona sem animar`, r.r);
  }
  await p.evaluate(() => window.__mark("tela estreita"));
  check.aoSair(() => p.setViewportSize({ width: 1280, height: 800 }));
  r = await reposiciona(p, CONFIG, () => p.setViewportSize({ width: 600, height: 800 }));
  check(r.ok, "Configurações em tela estreita (abas em linha): reposiciona sem animar", r.r);
  r = await reposiciona(p, CONFIG, () => p.setViewportSize({ width: 1280, height: 800 }));
  check(r.ok, "de volta à tela larga: reposiciona sem animar", r.r);
  await p.keyboard.press("Escape");
  await esperaFicha(p, "exit");

  // Aberta direto numa aba que não é a primeira (botão de IA sem chave): o destaque já nasce nela.
  const semDeslizar = await reposiciona(p, CONFIG, async () => {
    await p.locator(".composer button:has(.lucide-wand-sparkles)").click();
    await p.waitForSelector(`${CONFIG} > [role=tab][aria-selected=true]`);
  });
  const direto = await retangulos(p, CONFIG);
  direto.deslizou = semDeslizar.r.deslizou;
  const escolhida = await p.locator(`${CONFIG} [aria-selected=true]`).innerText();
  check(escolhida.trim() !== nomes[0].trim() && !direto.deslizou && direto.anims === 0 && direto.transform === "none", "aberta direto em outra aba: nada desliza", { escolhida, ...direto });
  await settle(p, ".drawer");
  check(parado(await retangulos(p, CONFIG)), "aberta direto em outra aba: o destaque coincide com ela", await retangulos(p, CONFIG));
  await p.keyboard.press("Escape");
  await esperaFicha(p, "exit");
}, { principal: true });

// Abrir a conversa fica fora da medida (é a cena 4): aqui os quadros são só do visualizador.
if (p) await openWithMedia(p, "Carlos");
await scene(p, "7 abrir e fechar imagem", async (check) => {
  await p.evaluate(() => window.__mark("abrir a imagem"));
  const seen = [];
  const watch = async () => { for (let i = 0; i < 6; i++) { seen.push(...(await anims(p, ".viewer-shell"))); await p.waitForTimeout(40); } };
  // Paisagem: cresce da miniatura. Imagem que passa de VIEWER_READY_WAIT entra sem voo (plano B do app): com a
  // máquina parada no clique não há voo para medir, e a cena abre de novo (até 3 vezes). Sem voo com a imagem a
  // tempo continua reprovando.
  let o;
  for (let vez = 1; ; vez++) {
    o = await openViewer(p, "IMG-PAISAGEM");
    const semVoo = o.frames[0]?.t > VIEWER_READY_WAIT && !(o.curva[0] && near(o.curva[0], o.thumb, 4));
    if (!semVoo || vez === 3) break;
    console.log(`         a imagem levou ${Math.round(o.frames[0].t)} ms para aparecer (o voo vale até ${VIEWER_READY_WAIT} ms): abre de novo`);
    await esperaAnims(p, ".viewer-shell .zoomable");
    await closeViewer(p);
    await esperaFicha(p, "exit");
  }
  seen.push(...o.anims);
  const first = o.curva[0];
  check(first?.anim && first.props.includes("transform"), "logo após o clique a imagem grande anima transform", first);
  check(usa(first, "move"), "o voo de abrir é a ficha move", first?.fichas);
  check(first && near(first, o.thumb, 4), "o primeiro quadro coincide com a miniatura (4 px)", { primeiro: first, miniatura: o.thumb });
  // Sem placa de vídeo o voo começa tarde e passa da janela gravada: o repouso é lido depois que ele acaba.
  await esperaAnims(p, ".viewer-shell .zoomable");
  const rest = await p.evaluate(() => { const b = document.querySelector(".viewer-shell .zoomable"); return { tf: getComputedStyle(b).transform, clip: getComputedStyle(b).clipPath, anims: b.getAnimations().length }; });
  check(rest.tf === "none" && rest.clip === "none" && rest.anims === 0, "no fim, imagem em repouso sem transform nem recorte sobrando", rest);
  const ratio = SIZE["IMG-PAISAGEM"][0] / SIZE["IMG-PAISAGEM"][1];
  const proporcao = (lista, r) => lista.every((f) => Math.abs(f.w / f.h / r - 1) <= 0.02);
  check(o.curva.length > 1 && proporcao([...o.curva, ...o.frames], ratio), "proporção constante no voo (2%)");
  const pouso = await p.evaluate(() => document.querySelector(".viewer-shell .zoomable img").getBoundingClientRect().width);
  // Pico e chegada da mesma curva: a chegada da tira de miniaturas muda o tamanho final no meio do voo.
  const pico = Math.max(...o.curva.map((f) => f.w));
  const chegada = o.curva.at(-1)?.w;
  check(pico > chegada + 1, "o voo passa do tamanho final e volta (quique da mola)", { pico: +pico.toFixed(1), chegada: +chegada?.toFixed(1) });
  await watch();
  await p.evaluate(() => window.__mark("fechar a imagem"));
  const c = await closeViewer(p, true);
  seen.push(...c.lista);
  check(c.end?.props.includes("transform"), "ao fechar, a imagem anima de volta", c.end);
  check(c.end && near(c.end, o.thumb, 8), "o voo de volta termina na miniatura (8 px)", { fim: c.end, miniatura: o.thumb });
  check(usa(c.end, "exit"), "a volta é a ficha exit", c.end?.fichas);
  noPrazo(check, saiuNaFicha(c.dur), "o visualizador sai do DOM no tempo da ficha exit, com folga", c.dur);
  await esperaFicha(p, "exit");
  check((await p.locator(".viewer-shell").count()) === 0 && (await p.locator(".message-row").count()) > 0, "Esc e clique repetidos na saída não quebram nada (conversa aberta)");
  check(await p.evaluate(() => !!document.activeElement?.querySelector?.('img[data-media-id="IMG-PAISAGEM"]')), "o foco volta para a miniatura");
  // Fechar no meio do voo: a volta parte de onde a imagem está, sem saltar para o tamanho cheio.
  await p.evaluate(() => window.__mark("fechar no meio do voo"));
  const meio = await p.evaluate(({ id, quando }) => new Promise((done) => {
    const thumb = document.querySelector(`img[data-media-id="${id}"]`);
    const btn = thumb.closest("button") ?? thumb;
    btn.focus();
    btn.click();
    const step = () => {
      const box = document.querySelector(".viewer-shell .zoomable");
      const img = box?.querySelector("img");
      const voo = box?.getAnimations()[0];
      if (!voo || !img || !img.getBoundingClientRect().width) return requestAnimationFrame(step);
      // Voo parado em `quando` ms, medido, solto e fechado no mesmo passo: não depende de relógio.
      const caixa = (r) => ({ x: r.x, y: r.y, w: r.width, h: r.height });
      voo.pause();
      voo.currentTime = quando;
      const antes = caixa(img.getBoundingClientRect());
      voo.play();
      document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      const volta = box.getAnimations()[0];
      let depois = caixa(img.getBoundingClientRect());
      if (volta) {
        const agora = volta.currentTime ?? 0;
        volta.currentTime = 0;
        depois = caixa(img.getBoundingClientRect());
        volta.currentTime = agora;
      }
      done({ antes, depois, miniatura: caixa(thumb.getBoundingClientRect()), fichas: volta ? window.__fichas(volta) : [], saindo: !!document.querySelector(".viewer-shell[data-closing]") || volta !== voo });
    };
    requestAnimationFrame(step);
  }), { id: "IMG-PAISAGEM", quando: 90 });
  check(meio.antes.w > meio.miniatura.w + 4 && meio.antes.w < pouso - 4, "o Esc chegou no meio do voo (imagem entre a miniatura e o tamanho final)", { antes: meio.antes.w, miniatura: meio.miniatura.w, pouso });
  check(near(meio.antes, meio.depois, 2) && meio.fichas.includes("exit"), "fechar no meio do voo: a volta (ficha exit) parte de onde a imagem está (2 px)", meio);
  await p.waitForSelector(".viewer-shell", { state: "detached" });
  check(await p.evaluate(() => !!document.activeElement?.querySelector?.('img[data-media-id="IMG-PAISAGEM"]')), "fechar no meio do voo: o foco volta para a miniatura");
  // Álbum: miniatura recortada (cover), voo com clip-path e sem distorcer.
  await p.evaluate(() => window.__mark("abrir a imagem do álbum"));
  const a = await openViewer(p, "IMG-ALBUM-2");
  seen.push(...a.anims);
  check(a.curva[0]?.props.includes("clipPath"), "álbum: o voo usa clip-path", a.curva[0]);
  const ar = SIZE["IMG-ALBUM-2"][0] / SIZE["IMG-ALBUM-2"][1];
  check(a.curva.length > 1 && proporcao([...a.curva, ...a.frames], ar), "álbum: proporção constante no voo (2%)", a.curva.map((f) => +(f.w / f.h).toFixed(3)).slice(0, 8));
  await watch();
  await p.evaluate(() => window.__mark("fechar a imagem do álbum"));
  const ca = await closeViewer(p);
  seen.push(...ca.lista);
  noPrazo(check, saiuNaFicha(ca.dur), "álbum: fecha no tempo da ficha exit, com folga", ca.dur);
  check(seen.length > 0 && seen.every((x) => x.props.every((k) => ALLOWED.includes(k))), "só transform, opacity, clip-path e filter", [...new Set(seen.map((x) => `${x.el}:${x.props}`))]);
  check(await p.evaluate(() => [...document.querySelectorAll("img[data-media-id]")].every((i) => getComputedStyle(i).visibility !== "hidden" && getComputedStyle(i).opacity === "1")), "nenhuma miniatura presa invisível");
}, { principal: true });

// Cenário 8: modais, painéis, menus, seletor de emoji e avisos saem animados, sem clique nem tecla durante a saída.
if (p) {
  await p.locator(".chat-item", { hasText: "Carlos" }).first().click();
  await p.waitForSelector(".message-row");
  await esperaFicha(p, "bubble");
}
const chatStill = chatOpen(p);

await exitScene("Configurações", async (check) => {
  const open = () => p.getByLabel("Abrir configurações").click();
  await open();
  await p.waitForSelector(".drawer__panel--settings");
  await settle(p, ".drawer");
  await exitChecks(p, check, "Configurações (Esc)", ".drawer", () => p.keyboard.press("Escape"), { below: chatStill, focus: focusIs(p, '[aria-label="Abrir configurações"]') });
  await open();
  await p.waitForSelector(".drawer__panel--settings");
  await exitChecks(p, check, "Configurações (X)", ".drawer", () => p.getByLabel("Fechar configurações").click(), { below: chatStill });
  await open();
  await p.waitForSelector(".drawer__panel--settings");
  await exitChecks(p, check, "Configurações (clique fora)", ".drawer", () => p.locator(".drawer__overlay").click({ position: { x: 8, y: 8 } }), { below: chatStill });
  // Reabrir durante a saída.
  await open();
  await p.waitForSelector(".drawer__panel--settings");
  await esperaAnims(p, ".drawer__panel--settings");
  await p.keyboard.press("Escape");
  await p.waitForTimeout(MOTION.exit.duration * 0.4);
  await p.evaluate(() => document.querySelector('[aria-label="Abrir configurações"]').click());
  await esperaFicha(p, "panel");
  check((await p.locator(".drawer").count()) === 1 && (await p.locator(".drawer[data-closing]").count()) === 0, "Configurações: reabrir durante a saída deixa um painel só, aberto");
  await p.keyboard.press("Escape");
  await sumiu(p, ".drawer");
  check((await p.locator(".drawer").count()) === 0, "Configurações: fecha de novo depois de reaberta");
  check(await p.evaluate(() => document.querySelectorAll("[data-closing], [inert]").length === 0), "nada preso com data-closing ou inert");
});

await exitScene("Notas", async (check) => {
  const toggle = () => p.locator(".chat-pane__notes-toggle");
  await toggle().click();
  await p.waitForSelector(".notes");
  await settle(p, ".notes");
  await exitChecks(p, check, "Notas (X)", ".notes", () => p.getByLabel("Fechar notas e lembretes").click(), { below: chatStill, focus: focusIs(p, '[title="Notas e lembretes"]') });
  await toggle().click();
  await p.waitForSelector(".notes");
  await esperaAnims(p, ".notes");
  // Reabrir durante a saída (o botão de notas na barra da conversa).
  await p.getByLabel("Fechar notas e lembretes").click();
  await p.waitForTimeout(MOTION.exit.duration * 0.4);
  await p.evaluate(() => document.querySelector(".chat-pane__notes-toggle").click());
  await esperaFicha(p, "panel");
  check((await p.locator(".notes").count()) === 1 && (await p.locator(".notes[data-closing]").count()) === 0, "Notas: reabrir durante a saída deixa um painel só, aberto");
  await p.evaluate(() => document.querySelector(".chat-pane__notes-toggle").click());
  await sumiu(p, ".notes");
  check((await p.locator(".notes").count()) === 0, "Notas: fecha pelo botão da barra");
});

await exitScene("Perfil do contato", async (check) => {
  await p.locator(".chat-pane__who").click();
  await p.waitForSelector(".profile");
  await settle(p, ".profile");
  await exitChecks(p, check, "Perfil (X)", ".profile", () => p.getByLabel("Fechar perfil").click(), { below: chatStill });
  // Trocar de Perfil para Notas não deixa os dois na tela.
  await p.locator(".chat-pane__who").click();
  await p.waitForSelector(".profile");
  await esperaAnims(p, ".profile");
  await p.locator(".chat-pane__notes-toggle").click();
  await p.waitForSelector(".notes");
  await sumiu(p, ".profile");
  const lados = { notas: await p.locator(".notes").count(), perfil: await p.locator(".profile").count() };
  check(lados.notas === 1 && lados.perfil === 0, "Perfil para Notas: um painel lateral só, sem sobrepor", lados);
  await p.locator(".chat-pane__notes-toggle").click();
  await esperaFicha(p, "exit");
});

await exitScene("Modal (favoritas)", async (check) => {
  const open = () => p.getByLabel("Mensagens favoritas").click();
  await open();
  await p.waitForSelector(".modal");
  await settle(p, ".modal");
  await exitChecks(p, check, "Modal (Esc)", ".modal", () => p.keyboard.press("Escape"), { below: chatStill, focus: focusIs(p, '[aria-label="Mensagens favoritas"]') });
  await open();
  await p.waitForSelector(".modal");
  await exitChecks(p, check, "Modal (X)", ".modal", () => p.locator(".modal").getByLabel("Fechar").first().click());
  // Fechou e já clicou no campo de texto: o foco fica no campo, a janela que saiu não o puxa de volta.
  await open();
  await p.waitForSelector(".modal");
  await esperaAnims(p, ".modal");
  await p.keyboard.press("Escape");
  await p.locator(".composer textarea").click();
  await esperaFicha(p, "exit");
  check(await p.evaluate(() => document.activeElement?.tagName === "TEXTAREA"), "Modal: clicar no campo de texto durante a saída mantém o foco no campo");
  await open();
  await p.waitForSelector(".modal");
  await exitChecks(p, check, "Modal (clique fora)", ".modal", () => p.locator(".modal__overlay").click({ position: { x: 8, y: 8 } }));
  await open();
  await p.waitForSelector(".modal");
  await esperaAnims(p, ".modal");
  await p.keyboard.press("Escape");
  await p.waitForTimeout(MOTION.exit.duration * 0.4);
  await p.evaluate(() => document.querySelector('[aria-label="Mensagens favoritas"]').click());
  await esperaFicha(p, "panel");
  check((await p.locator(".modal").count()) === 1 && (await p.locator(".modal[data-closing]").count()) === 0, "Modal: reabrir durante a saída deixa um só, aberto");
  await p.keyboard.press("Escape");
  await sumiu(p, ".modal");
  check((await p.locator(".modal").count()) === 0, "Modal: fecha de novo depois de reaberto");
}, { principal: true });

await exitScene("Menu da conversa (lista)", async (check) => {
  const item = () => p.locator(".chat-item").nth(2);
  await item().click({ button: "right" });
  await p.waitForSelector(".ctx-menu--chat");
  await settle(p, ".ctx-menu--chat");
  const saida = await exitChecks(p, check, "Menu da conversa (Esc)", ".ctx-menu--chat", () => p.keyboard.press("Escape"), { below: chatStill });
  check(saida.props.includes("transform") && saida.props.includes("opacity"), "Menu da conversa: sai encolhendo e esmaecendo", saida.props);
  check(await item().evaluate((el) => document.activeElement === el), "Menu da conversa: o foco volta para a conversa de onde ele abriu");
  await item().click({ button: "right" });
  await p.waitForSelector(".ctx-menu--chat");
  await exitChecks(p, check, "Menu da conversa (clique fora)", ".ctx-menu--chat", () => p.mouse.click(700, 700));
  await item().click({ button: "right" });
  await p.waitForSelector(".ctx-menu--chat");
  await esperaAnims(p, ".ctx-menu--chat");
  await p.keyboard.press("Escape");
  await p.waitForTimeout(MOTION.exit.duration * 0.4);
  await p.locator(".chat-item").nth(3).click({ button: "right" });
  await esperaFicha(p, "panel");
  check((await p.locator(".ctx-menu--chat").count()) === 1 && (await p.locator(".ctx-menu--chat[data-closing]").count()) === 0, "Menu da conversa: abrir outro durante a saída deixa um menu só, aberto");
  await p.keyboard.press("Escape");
  await esperaFicha(p, "exit");
}, { principal: true });

await exitScene("Menu da mensagem e aviso", async (check) => {
  const bubble = () => p.locator(".bubble").last();
  const mais = () => p.locator(".message-row").last().getByRole("button", { name: "Mais opções" });
  await p.locator(".message-row").last().hover();
  await mais().click();
  await p.waitForSelector('[aria-label="Opções da mensagem"]');
  await settle(p, '[aria-label="Opções da mensagem"]');
  const saida = await exitChecks(p, check, "Menu da mensagem (Esc)", '[aria-label="Opções da mensagem"]', () => p.keyboard.press("Escape"), { below: chatStill });
  check(saida.props.includes("transform") && saida.props.includes("opacity"), "Menu da mensagem: sai encolhendo e esmaecendo", saida.props);
  check(await mais().evaluate((el) => document.activeElement === el), "Menu da mensagem: o foco volta para o botão de mais opções");
  await bubble().click({ button: "right" });
  await p.waitForSelector('[aria-label="Opções da mensagem"]');
  await exitChecks(p, check, "Menu da mensagem (clique fora)", '[aria-label="Opções da mensagem"]', () => p.locator(".list-pane__header").click({ position: { x: 4, y: 4 } }));
  // Escolher um item: a ação roda na hora (aviso de cópia) e o menu sai animado.
  await bubble().click({ button: "right" });
  await p.waitForSelector('[aria-label="Opções da mensagem"]');
  await esperaAnims(p, '[aria-label="Opções da mensagem"]');
  await p.evaluate(() => window.__mark("escolher Copiar"));
  await watchExit(p, '[aria-label="Opções da mensagem"]');
  await p.getByRole("menuitem", { name: "Copiar", exact: true }).click();
  const sel = await exitResult(p);
  check(sel.closing && sel.anims > 0 && sel.foraDaFicha.length === 0, "Menu da mensagem: escolher um item também sai animado", sel);
  noPrazo(check, saiuNaFicha(sel.dur), "Menu da mensagem: o item escolhido fecha o menu no tempo da ficha exit", sel.dur);
  await p.waitForSelector(".toast", { timeout: 1500 });
  check((await p.locator(".toast").count()) >= 1, "a ação do item rodou na hora (o aviso apareceu)");
  // Aviso: sai deslizando e esmaecendo.
  await exitChecks(p, check, "Aviso (X)", ".toast", () => p.getByLabel("Fechar aviso").first().click(), { below: chatStill, transicao: true });
  // Dois avisos: o que sai não leva o outro junto.
  await p.evaluate(() => window.__mark("dois avisos"));
  for (let i = 0; i < 2; i++) {
    await bubble().click({ button: "right" });
    await p.getByRole("menuitem", { name: "Copiar", exact: true }).click();
    await esperaFicha(p, "panel");
  }
  const before = await p.locator(".toast").count();
  await p.evaluate(() => { window.__meio = window.__quando(() => (document.querySelector(".toast[data-closing]") ? { total: document.querySelectorAll(".toast").length, saindo: document.querySelectorAll(".toast[data-closing]").length } : null)); });
  await p.getByLabel("Fechar aviso").first().click();
  const mid = (await p.evaluate(() => window.__meio)) ?? {};
  await sumiu(p, ".toast[data-closing]");
  const after = await p.locator(".toast").count();
  check(before >= 2 && mid.saindo === 1 && mid.total === before && after === before - 1, "Aviso: o que sai fica na pilha até acabar; o outro continua", { before, mid, after });
  await swallowToast(p);
  await esperaFicha(p, "exit");
  check((await p.locator(".toast").count()) === 0, "avisos todos fora do DOM");
}, { principal: true });

await exitScene("Seletor de emoji", async (check) => {
  const btn = () => p.locator('button[aria-label="Emojis"]');
  await btn().click();
  await p.waitForSelector(".emoji-picker");
  await settle(p, ".emoji-picker");
  await exitChecks(p, check, "Emoji (Esc)", ".emoji-picker", () => p.keyboard.press("Escape"), { below: chatStill });
  await btn().click();
  await p.waitForSelector(".emoji-picker");
  const saida = await exitChecks(p, check, "Emoji (botão)", ".emoji-picker", () => btn().click());
  check(saida.props.includes("transform") && saida.props.includes("opacity"), "Emoji: sai encolhendo e esmaecendo", saida.props);
  // Reabrir durante a saída.
  await btn().click();
  await p.waitForSelector(".emoji-picker");
  await esperaAnims(p, ".emoji-picker");
  await p.keyboard.press("Escape");
  await p.waitForTimeout(MOTION.exit.duration * 0.4);
  await p.evaluate(() => document.querySelector('button[aria-label="Emojis"]').click());
  await esperaFicha(p, "panel");
  check((await p.locator(".emoji-picker").count()) === 1 && (await p.locator(".emoji-picker[data-closing]").count()) === 0, "Emoji: reabrir durante a saída deixa um seletor só, aberto");
  await p.keyboard.press("Escape");
  await esperaFicha(p, "exit");
});

// ---------- menus e seletores: origem e cascata (C8) ----------
const MENU = '[aria-label="Opções da mensagem"]';
const CONVERSA = ".ctx-menu--chat";
const centro = (loc) => loc.evaluate((el) => { const r = el.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; });
/**
 * `const q = await vigiaEntrada(p, painel, itens); ...gatilho...; await q()`: no primeiro quadro em que o painel anima,
 * lê de uma vez a ficha, a escala de partida, a caixa e a origem, os itens (atraso, ficha, de onde partem) e o foco.
 */
async function vigiaEntrada(p, sel, itens) {
  await p.evaluate(({ sel, itens }) => {
    window.__entrada = new Promise((done) => {
      const t0 = performance.now();
      // Estado no primeiro quadro (adiantando a animação e devolvendo).
      const inicio = (el, a) => {
        const agora = a.currentTime;
        a.currentTime = a.effect.getTiming().delay;
        const cs = getComputedStyle(el);
        const m = new DOMMatrixReadOnly(cs.transform);
        const r = { escala: +m.a.toFixed(3), x: +m.e.toFixed(1), y: +m.f.toFixed(1), opacidade: +cs.opacity };
        a.currentTime = agora;
        return r;
      };
      const step = () => {
        const el = document.querySelector(`${sel}:not([data-closing])`);
        const a = el?.getAnimations()[0];
        if (!a) return performance.now() - t0 > 2500 ? done(null) : requestAnimationFrame(step);
        const ativo = document.activeElement;
        const foco = { dentro: el.contains(ativo), primeiro: ativo === el.querySelector("[role^=menuitem]:not(:disabled)"), tag: ativo?.tagName?.toLowerCase() };
        const lista = itens ? [...document.querySelectorAll(itens)].map((x) => {
          const an = x.getAnimations().find((n) => n instanceof CSSAnimation);
          return an ? { atraso: Math.round(Number(an.effect.getTiming().delay)), nome: an.animationName, fichas: window.__fichas(an), props: window.__props(an), de: inicio(x, an) } : null;
        }) : [];
        const de = inicio(el, a);
        const info = { nome: a.animationName, fichas: window.__fichas(a), props: window.__props(a) };
        // Caixa sem o encolhimento da entrada: no último quadro dela.
        const agora = a.currentTime;
        a.currentTime = Number(a.effect.getTiming().duration) - 0.01;
        const r = el.getBoundingClientRect();
        a.currentTime = agora;
        const [ox, oy] = getComputedStyle(el).transformOrigin.split(" ").map(parseFloat);
        done({ ...info, de, foco, itens: lista, caixa: { x: r.x, y: r.y, w: r.width, h: r.height }, origem: { x: r.x + ox, y: r.y + oy }, internas: el.getAnimations({ subtree: true }).filter((x) => x.effect.target !== el && x instanceof CSSAnimation).length });
      };
      requestAnimationFrame(step);
    });
  }, { sel, itens });
  return () => p.evaluate(() => window.__entrada);
}
/** A origem é o `ponto` do gatilho (preso à caixa, quando o painel precisou se afastar da borda). */
const naOrigem = (e, ponto) => {
  if (!e) return false;
  const x = Math.min(Math.max(ponto.x, e.caixa.x), e.caixa.x + e.caixa.w);
  const y = Math.min(Math.max(ponto.y, e.caixa.y), e.caixa.y + e.caixa.h);
  return Math.abs(e.origem.x - x) <= 2 && Math.abs(e.origem.y - y) <= 2;
};
function confereEntrada(check, nome, e, ponto, escala = 0.8) {
  check(e && usa(e, "fast") && e.props.every((k) => k === "transform" || k === "opacity") && e.props.includes("transform"), `${nome}: painel com a ficha fast, só transform e opacity`, e && { nome: e.nome, fichas: e.fichas, props: e.props });
  check(e && Math.abs(e.de.escala - escala) < 0.01 && e.de.opacidade === 0, `${nome}: parte de escala ${escala} e opacidade 0`, e?.de);
  check(naOrigem(e, ponto), `${nome}: cresce do gatilho (transform-origin a até 2 px)`, e && { origem: e.origem, ponto, caixa: e.caixa });
}
/** Itens em passos de `STAGGER.item` até o `ate`º; os seguintes entram junto com ele (menu: 4, para se ler logo). */
function confereCascata(check, nome, itens, ficha = "fast", de = { y: 4, escala: 1 }, ate = 4) {
  const atrasos = itens.map((x) => x?.atraso);
  check(itens.length > 1 && atrasos.every((d, i) => d === Math.min(i, ate - 1) * STAGGER.item), `${nome}: cascata de ${STAGGER.item} ms até o ${ate}º item`, atrasos);
  check(itens.every((x) => x && usa(x, ficha) && x.props.every((k) => k === "transform" || k === "opacity") && x.de.opacidade === 0 && Math.abs(x.de.y - de.y) < 0.5 && Math.abs(x.de.escala - de.escala) < 0.01), `${nome}: cada item com a ficha ${ficha}`, itens.find((x) => !(x && usa(x, ficha) && x.de.opacidade === 0 && Math.abs(x.de.y - de.y) < 0.5 && Math.abs(x.de.escala - de.escala) < 0.01)) ?? itens);
}
/** Saída lida na curva: escala só diminui, de 1 até no máximo .95 (encolhe de leve, sem quique). */
async function saidaSemQuique(p, check, nome, sel, como, fim = 0.95) {
  await esperaAnims(p, sel);
  await watchExit(p, sel);
  await como();
  const r = await exitResult(p);
  const escalas = r.curva.map((q) => q.escala);
  check(r.closing && escalas.length > 1 && escalas.every((v, i) => v >= fim - 0.001 && v <= 1 && (i === 0 || v <= escalas[i - 1])), `${nome}: sai encolhendo até ${fim}, sem passar do alvo`, escalas);
}
/** Animações de entrada em curso dentro de `sel` (CSS, fora as transições). */
const entrando = (p, sel) => p.evaluate((s) => window.__entrando(s), sel);
/** `const q = await vigiaConteudo(p, painel, sel); ...gatilho...; await q()`: no instante em que o conteúdo `sel` começa a entrar, o que anima nele e no painel. */
async function vigiaConteudo(p, painel, sel) {
  await p.evaluate(({ painel, sel }) => {
    window.__conteudo = window.__quando(() => {
      const dentro = window.__entrando(sel);
      return dentro.length ? { dentro, painel: window.__entrando(painel) } : null;
    });
  }, { painel, sel });
  return async () => (await p.evaluate(() => window.__conteudo)) ?? { dentro: [], painel: [] };
}

await scene(p, "12 menus: origem e cascata", async (check) => {
  await p.evaluate(() => window.__mark("menu da mensagem no meio"));
  const linha = (texto) => p.locator(".message-row", { hasText: texto });
  const jidAtual = (await p.evaluate(() => fetch("/api/chats").then((x) => x.json()))).find((c) => c.name.startsWith("Carlos")).jid;
  await receive(p, jidAtual, "Mensagem para os menus.");
  await esperaFicha(p, "bubble");
  const balao = linha("Mensagem para os menus.").locator(".bubble");
  // Meio da tela: rola para sobrar conversa embaixo dela.
  for (let i = 1; i <= 9; i++) await receive(p, jidAtual, `Linha de baixo ${i}`);
  await esperaFicha(p, "bubble");
  await balao.evaluate((el) => el.scrollIntoView({ block: "center", behavior: "instant" }));
  await p.waitForTimeout(100);
  let c = await centro(balao);
  let q = await vigiaEntrada(p, MENU, `${MENU} > *`);
  await p.mouse.click(c.x, c.y - 4, { button: "right" });
  let e = await q();
  confereEntrada(check, "mensagem (botão direito no meio)", e, { x: c.x, y: c.y - 4 });
  check(e && Math.abs(e.caixa.y - (c.y - 4)) <= 1, "no meio da tela o menu abre para baixo do clique", e?.caixa);
  check(e && e.itens.length > 7, "menu da mensagem com mais de 7 itens", e?.itens.length);
  confereCascata(check, "mensagem", e?.itens ?? []);
  check(e?.foco.primeiro, "o primeiro item tem o foco já no primeiro quadro", e?.foco);
  await p.keyboard.press("ArrowDown");
  check(await p.evaluate(() => document.activeElement === document.querySelectorAll('[aria-label="Opções da mensagem"] [role=menuitem]')[1]), "as setas andam durante a entrada");

  // Submenu e voltar: o conteúdo novo sobe junto, sem cascata e sem o painel animar de novo.
  await esperaAnims(p, MENU);
  for (const [nome, gatilho] of [["Fixar", () => p.getByRole("menuitem", { name: "Fixar", exact: true }).click()], ["voltar", () => p.locator(`${MENU} .ctx-menu__back`).click()]]) {
    const q = await vigiaConteudo(p, MENU, `${MENU} > *`);
    await gatilho();
    const { dentro, painel } = await q();
    check(dentro.length > 1 && dentro.every((x) => x.atraso === 0 && x.fichas.includes("fast")), `mensagem, ${nome}: o conteúdo entra junto, com a ficha fast`, dentro.slice(0, 4));
    check(dentro.length > 0 && painel.length === 0, `mensagem, ${nome}: o painel não anima de novo`);
    await esperaAnims(p, MENU);
  }
  // Emojis embutidos: sobem junto; não animam como seletor.
  const emojis = await vigiaConteudo(p, MENU, `${MENU} .emoji-picker`);
  await p.getByRole("menuitem", { name: "Mais emojis" }).click();
  const { dentro: embutido, painel } = await emojis();
  check(embutido.length === 1 && embutido[0].nome === "motion-item-in" && embutido[0].fichas.includes("fast"), "emojis embutidos no menu: sobem como o conteúdo de um submenu", embutido);
  check(embutido.length > 0 && painel.length === 0, "emojis embutidos: o painel não anima de novo");
  await esperaAnims(p, MENU);
  await saidaSemQuique(p, check, "mensagem (emojis embutidos)", MENU, () => p.keyboard.press("Escape"));

  // Perto do rodapé: vira para cima e ainda cresce do clique.
  await p.evaluate(() => window.__mark("menu perto do rodapé"));
  await p.locator(".messages").evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await esperaFicha(p, "fast");
  c = await centro(linha("Linha de baixo 9").locator(".bubble"));
  q = await vigiaEntrada(p, MENU, `${MENU} > *`);
  await p.mouse.click(c.x, c.y, { button: "right" });
  e = await q();
  confereEntrada(check, "mensagem (rodapé)", e, c);
  check(e && Math.abs(e.caixa.y + e.caixa.h - c.y) <= 1, "perto do rodapé o menu abre para cima do clique", e?.caixa);
  await saidaSemQuique(p, check, "mensagem (rodapé)", MENU, () => p.keyboard.press("Escape"));

  // Canto inferior direito da janela (o ponto fica fora do painel, que se afasta da borda).
  const canto = { x: 1276, y: 796 };
  q = await vigiaEntrada(p, MENU, null);
  await p.evaluate(({ x, y }) => [...document.querySelectorAll(".message-row .bubble")].at(-1).dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: x, clientY: y })), canto);
  e = await q();
  confereEntrada(check, "mensagem (canto inferior direito)", e, canto);
  check(e && e.caixa.x + e.caixa.w <= 1272.5 && e.caixa.y + e.caixa.h <= 800, "canto: o menu cabe na tela", e?.caixa);
  await p.keyboard.press("Escape");
  await esperaFicha(p, "exit");

  // Botão "mais": cresce do centro do botão.
  await p.evaluate(() => window.__mark("menu pelo botão mais"));
  await linha("Linha de baixo 5").hover();
  const mais = linha("Linha de baixo 5").getByRole("button", { name: "Mais opções" });
  c = await centro(mais);
  q = await vigiaEntrada(p, MENU, null);
  await mais.click();
  confereEntrada(check, "mensagem (botão mais)", await q(), c);
  await p.keyboard.press("Escape");
  await esperaFicha(p, "exit");

  // Pelo teclado (contextmenu sem ponto do mouse): cresce do elemento em foco.
  await linha("Linha de baixo 5").hover();
  await mais.focus();
  c = await centro(mais);
  q = await vigiaEntrada(p, MENU, null);
  await mais.evaluate((el) => el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 0, clientY: 0 })));
  confereEntrada(check, "mensagem (teclado)", await q(), c);

  // Segundo menu enquanto o primeiro sai: começa do zero no lugar novo.
  await esperaAnims(p, MENU);
  await p.keyboard.press("Escape");
  await p.waitForTimeout(MOTION.exit.duration * 0.3);
  c = await centro(linha("Linha de baixo 2").locator(".bubble"));
  q = await vigiaEntrada(p, MENU, `${MENU} > *`);
  await p.mouse.click(c.x, c.y, { button: "right" });
  e = await q();
  confereEntrada(check, "segundo menu durante a saída do primeiro", e, c);
  confereCascata(check, "segundo menu", e?.itens ?? []);
  check((await p.locator(MENU).count()) === 1, "um menu só na tela");
  await p.keyboard.press("Escape");
  await esperaFicha(p, "exit");

  // Menu da conversa.
  await p.evaluate(() => window.__mark("menu da conversa"));
  const conversa = p.locator(".chat-item").nth(2);
  c = await centro(conversa);
  q = await vigiaEntrada(p, CONVERSA, `${CONVERSA} > *`);
  await p.mouse.click(c.x, c.y, { button: "right" });
  e = await q();
  confereEntrada(check, "conversa (botão direito)", e, c);
  confereCascata(check, "conversa", e?.itens ?? []);
  check(e?.foco.primeiro, "conversa: o primeiro item tem o foco já no primeiro quadro", e?.foco);
  await esperaAnims(p, CONVERSA);
  for (const [nome, gatilho] of [["Silenciar", () => p.getByRole("menuitem", { name: "Silenciar" }).click()], ["voltar", () => p.locator(`${CONVERSA} .ctx-menu__back`).click()]]) {
    const q = await vigiaConteudo(p, CONVERSA, `${CONVERSA} > *`);
    await gatilho();
    const { dentro, painel } = await q();
    check(dentro.length > 1 && dentro.every((x) => x.atraso === 0 && x.fichas.includes("fast")), `conversa, ${nome}: o conteúdo entra junto, com a ficha fast`, dentro.slice(0, 4));
    check(dentro.length > 0 && painel.length === 0, `conversa, ${nome}: o painel não anima de novo`);
    await esperaAnims(p, CONVERSA);
  }
  await saidaSemQuique(p, check, "conversa", CONVERSA, () => p.keyboard.press("Escape"));
  const ultima = p.locator(".chat-item").last();
  await ultima.scrollIntoViewIfNeeded();
  const caixa = await ultima.boundingBox();
  const baixo = { x: caixa.x + 40, y: Math.min(caixa.y + caixa.height - 6, 794) };
  q = await vigiaEntrada(p, CONVERSA, null);
  await p.mouse.click(baixo.x, baixo.y, { button: "right" });
  e = await q();
  confereEntrada(check, "conversa (rodapé da lista)", e, baixo);
  await p.keyboard.press("Escape");
  await esperaFicha(p, "exit");
  await p.locator(".chat-list").evaluate((el) => { el.parentElement.scrollTop = 0; });

  // Seletor de reação e "quem reagiu".
  await p.evaluate(() => window.__mark("seletor de reação"));
  await p.locator(".messages").evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await esperaFicha(p, "fast");
  await linha("Linha de baixo 4").hover();
  const reagir = linha("Linha de baixo 4").getByRole("button", { name: "Reagir", exact: true });
  c = await centro(reagir);
  q = await vigiaEntrada(p, ".reaction-picker", ".reaction-picker > *");
  await reagir.click();
  e = await q();
  confereEntrada(check, "reagir", e, c);
  confereCascata(check, "reagir", e?.itens ?? [], "detail", { y: 0, escala: 0.6 }, 6);
  check(e?.foco.primeiro, "reagir: o primeiro emoji tem o foco já no primeiro quadro", e?.foco);
  await saidaSemQuique(p, check, "reagir", ".reaction-picker", () => p.keyboard.press("Escape"));
  check((await p.locator(".reaction-picker").count()) === 0, "reagir: saiu do DOM");

  await p.evaluate(() => window.__mark("quem reagiu"));
  const comReacao = { ...message(jidAtual, `QUEM-${seq}`, "Mensagem com reações."), reactions: [{ emoji: "👍", fromMe: false, name: "Ana" }, { emoji: "❤️", fromMe: true, name: "Você" }] };
  p.sent.push(comReacao);
  await p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:message", { detail: m })), comReacao);
  await esperaFicha(p, "bubble");
  const chip = linha("Mensagem com reações.").locator(".reaction").first();
  q = await vigiaEntrada(p, ".reactors", null);
  await chip.click();
  e = await q();
  // Medido depois: o foco na "minha" linha pode rolar a conversa para mostrar a lista.
  confereEntrada(check, "quem reagiu", e, await centro(chip));
  await saidaSemQuique(p, check, "quem reagiu", ".reactors", () => p.keyboard.press("Escape"));
  check((await p.locator(".reactors").count()) === 0, "quem reagiu: saiu do DOM");

  // Seletor de emoji do campo: grande, parte de .9, sem cascata.
  await p.evaluate(() => window.__mark("seletor de emoji"));
  const botao = p.locator('.composer button[aria-label="Emojis"]');
  c = await centro(botao);
  q = await vigiaEntrada(p, ".composer .emoji-picker", null);
  await botao.click();
  e = await q();
  confereEntrada(check, "emoji", e, c, 0.9);
  check(e?.internas === 0, "emoji: nenhum item em cascata", e?.internas);
  await saidaSemQuique(p, check, "emoji", ".composer .emoji-picker", () => botao.click());

  // Respostas rápidas: crescem de baixo, com cascata só ao abrir.
  await p.evaluate(() => window.__mark("respostas rápidas"));
  const campo = p.locator(".composer textarea");
  await campo.fill("");
  await campo.click();
  q = await vigiaEntrada(p, "#quick-menu", "#quick-menu > li");
  await p.keyboard.press("/");
  e = await q();
  // Medido depois: ao digitar, o microfone vira "enviar" e o campo muda de largura.
  confereEntrada(check, "respostas rápidas (/)", e, await centro(campo));
  check(e && Math.abs(e.origem.y - (e.caixa.y + e.caixa.h)) <= 2, "respostas rápidas crescem de baixo", e && { origem: e.origem, caixa: e.caixa });
  confereCascata(check, "respostas rápidas", e?.itens ?? []);
  await esperaAnims(p, "#quick-menu");
  // Espera o campo (e com ele a lista filtrada) e mais um quadro; a vigia vale desde antes da tecla.
  const digitado = async (texto) => {
    await p.waitForFunction((t) => document.querySelector(".composer textarea").value === t, texto);
    await p.evaluate(() => window.__quadro());
  };
  let filtro = "/";
  for (const tecla of ["b", "o", "a"]) {
    await vigiaNada(p, "#quick-menu, #quick-menu > li");
    await p.keyboard.press(tecla);
    await digitado((filtro += tecla));
    const animou = await viu(p);
    const itens = await p.locator("#quick-menu > li").count();
    check(itens > 0 && itens < 8 && animou.length === 0, `respostas rápidas: filtrar com "${tecla}" não anima de novo`, { itens, animou: animou.slice(0, 3) });
  }
  await vigiaNada(p, "#quick-menu > li");
  await p.keyboard.press("Backspace");
  await p.keyboard.press("Backspace");
  await p.keyboard.press("Backspace");
  await digitado("/");
  const voltou = await viu(p);
  check((await p.locator("#quick-menu > li").count()) === 8 && voltou.length === 0, "respostas rápidas: itens que voltam ao apagar não refazem a cascata", voltou.slice(0, 3));
  await saidaSemQuique(p, check, "respostas rápidas", "#quick-menu", () => p.keyboard.press("Backspace"));
  check((await p.locator("#quick-menu").count()) === 0, "respostas rápidas: saíram do DOM");
  const raio = p.getByRole("button", { name: "Respostas rápidas", exact: true });
  c = await centro(raio);
  q = await vigiaEntrada(p, "#quick-menu", null);
  await raio.click();
  confereEntrada(check, "respostas rápidas (botão)", await q(), c);
  await raio.click();
  await esperaFicha(p, "exit");

  // Tela estreita: os dois menus continuam crescendo do clique.
  await p.evaluate(() => window.__mark("tela estreita"));
  check.aoSair(() => p.setViewportSize({ width: 1280, height: 800 }));
  await p.setViewportSize({ width: 600, height: 800 });
  await p.waitForTimeout(150);
  c = await centro(linha("Linha de baixo 6").locator(".bubble"));
  q = await vigiaEntrada(p, MENU, null);
  await p.mouse.click(c.x, c.y, { button: "right" });
  confereEntrada(check, "mensagem em tela estreita", await q(), c);
  await p.keyboard.press("Escape");
  await esperaFicha(p, "exit");
  await p.locator(".chat-pane__back").click();
  await p.waitForTimeout(150);
  c = await centro(p.locator(".chat-item").nth(2));
  q = await vigiaEntrada(p, CONVERSA, null);
  await p.mouse.click(c.x, c.y, { button: "right" });
  confereEntrada(check, "conversa em tela estreita", await q(), c);
  await p.keyboard.press("Escape");
  await esperaFicha(p, "exit");
  await p.setViewportSize({ width: 1280, height: 800 });
  await p.waitForTimeout(150);
}, { principal: true });

// ---------- modais e painéis: entrada, cascata e interrupção (C9) ----------
// `abre` e `fecha` são o que se clica ('Escape' fecha pela tecla); `itens` são os blocos da cascata.
const PAINEIS = {
  modal: { nome: "modal (favoritas)", raiz: ".modal", sel: ".modal__panel", itens: ".modal__panel > *", abre: '[aria-label="Mensagens favoritas"]', fecha: "Escape" },
  config: { nome: "Configurações", raiz: ".drawer", sel: ".drawer__panel--settings", itens: ".drawer__panel--settings > .drawer__header, .settings-layout > *, .drawer__panel--settings > .drawer__footer", abre: '[aria-label="Abrir configurações"]', fecha: "Escape" },
  notas: { nome: "Notas", raiz: ".notes", sel: ".notes", itens: ".notes > .notes__header, .notes__body > *", abre: ".chat-pane__notes-toggle", fecha: '[aria-label="Fechar notas e lembretes"]' },
  perfil: { nome: "Perfil", raiz: ".profile", sel: ".profile", itens: ".profile > .notes__header, .profile .notes__body > *", abre: ".chat-pane__who", fecha: '[aria-label="Fechar perfil"]' },
  contatos: { nome: "Nova conversa", raiz: ".contacts-panel", sel: ".contacts-panel", itens: ".contacts-panel > *", abre: '[aria-label="Nova conversa"]:is(button)', fecha: '[aria-label="Voltar para as conversas"]' },
};
/**
 * Abre `alvo`, fecha a ~80 ms da entrada e lê, no mesmo instante da linha do tempo, onde ele estava (último
 * quadro da entrada) e onde a saída começa (primeiro dela); depois acompanha a saída até sair do DOM.
 */
const interrompe = (p, alvo) => p.evaluate(async ({ sel, abre, fecha, clique }) => {
  const botao = document.querySelector(abre);
  botao.focus();
  if (clique) {
    const r = botao.getBoundingClientRect();
    botao.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.x + r.width / 2, clientY: r.y + r.height / 2 }));
  } else botao.click();
  let el, a;
  const t0 = performance.now();
  do {
    await window.__quadro();
    el = document.querySelector(sel);
    a = el?.getAnimations().find((n) => n instanceof CSSAnimation);
  } while (!a && performance.now() - t0 < 5000);
  if (!a) return null;
  const ler = () => {
    const cs = getComputedStyle(el);
    const m = new DOMMatrixReadOnly(cs.transform);
    return { escala: +m.a.toFixed(4), x: +m.e.toFixed(2), y: +m.f.toFixed(2), opacidade: +(+cs.opacity).toFixed(3) };
  };
  // Entrada parada a 80 ms: fecha sempre no meio dela, por mais lenta que a máquina esteja.
  a.pause();
  a.currentTime = 80;
  const em = Math.round(a.currentTime);
  const dur = Number(a.effect.getTiming().duration);
  const antes = ler();
  if (fecha === "Escape") document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
  else document.querySelector(fecha).click();
  // O React aplica o `data-closing` em microtarefas, ainda no mesmo quadro.
  for (let i = 0; i < 5 && !el.closest("[data-closing]"); i++) await null;
  const saindo = !!el.closest("[data-closing]");
  const depois = ler();
  // O resto da saída, lido na curva dela.
  const resto = saindo ? window.__curva(el) : [];
  return { em, dur, saindo, antes, depois, resto };
}, alvo);
/** O primeiro quadro da saída coincide com o último da entrada e a saída segue dali, sem voltar para o tamanho cheio. */
function confereInterrupcao(check, nome, r) {
  const noMeio = r && r.em > 0 && r.em < r.dur && (Math.abs(r.antes.escala - 1) > 0.005 || Math.abs(r.antes.x) > 0.5 || Math.abs(r.antes.y) > 0.5 || r.antes.opacidade < 0.99);
  check(noMeio && r.saindo, `${nome}: fechado no meio da entrada, começa a sair no mesmo quadro`, r && { em: r.em, dur: r.dur, antes: r.antes, saindo: r.saindo });
  check(r && Math.abs(r.depois.escala - r.antes.escala) <= 0.02 && Math.abs(r.depois.x - r.antes.x) <= 2 && Math.abs(r.depois.y - r.antes.y) <= 2 && Math.abs(r.depois.opacidade - r.antes.opacidade) <= 0.05, `${nome}: a saída parte de onde a entrada estava (até 2% de escala e 2 px)`, r && { em: r.em, antes: r.antes, depois: r.depois });
  const opacidades = r ? [r.depois, ...r.resto].map((q) => q.opacidade) : [];
  // Contatos não esmaece: sai deslizando para a esquerda.
  const caminho = r ? [r.depois, ...r.resto] : [];
  const soDesce = opacidades.every((v, i) => i === 0 || v <= opacidades[i - 1] + 0.001);
  check(r && r.resto.length > 0 && soDesce && (nome === "Nova conversa" ? caminho.every((q, i) => i === 0 || q.x <= caminho[i - 1].x + 0.5) : opacidades.at(-1) < opacidades[0]), `${nome}: a saída segue dali, sem voltar atrás`, r && { opacidades, x: caminho.map((q) => q.x) });
}
/** Para a entrada no pico do quique e compara a faixa da borda esquerda com a de dentro do painel, com o que
 * está atrás pintado de magenta: fresta apareceria como diferença. */
async function fresta(p) {
  await p.locator(PAINEIS.contatos.abre).click();
  await p.waitForSelector(".contacts-panel");
  const marca = await p.addStyleTag({ content: ".list-pane > :not(.contacts-slot) { background: rgb(255, 0, 255) !important; } .list-pane > :not(.contacts-slot) * { visibility: hidden !important; }" });
  try {
    return await medeFresta(p);
  } finally {
    await marca.evaluate((el) => el.remove());
    await p.evaluate(() => { for (const a of document.getAnimations()) if (a.playState === "paused") a.play(); });
  }
}
async function medeFresta(p) {
  const pico = await p.evaluate(() => {
    const el = document.querySelector(".contacts-panel");
    const a = el.getAnimations().find((n) => n instanceof CSSAnimation);
    let t = 0, x = 0;
    for (let i = 0; i < Number(a.effect.getTiming().duration); i += 8) {
      a.currentTime = i;
      const e = new DOMMatrixReadOnly(getComputedStyle(el).transform).e;
      if (e > x) [t, x] = [i, e];
    }
    for (const anim of document.getAnimations()) if (anim.effect?.target?.closest(".contacts-panel")) { anim.pause(); anim.currentTime = t; }
    const s = document.querySelector(".contacts-slot").getBoundingClientRect();
    const fora = document.elementFromPoint(Math.max(0, s.x - 3), s.y + s.height / 2);
    return { t, x: +x.toFixed(1), slot: { x: s.x, y: s.y, w: s.width, h: s.height }, vazou: s.x >= 3 && !!fora?.closest(".contacts-panel") };
  });
  const { slot } = pico;
  const largura = Math.ceil(pico.x) + 4;
  const png = await p.screenshot({ clip: { x: slot.x + 2, y: slot.y + 30, width: largura, height: slot.h - 60 } });
  const diferentes = await p.evaluate(async ({ src, x }) => {
    const img = new Image();
    img.src = src;
    await img.decode();
    const c = Object.assign(document.createElement("canvas"), { width: img.width, height: img.height });
    const g = c.getContext("2d");
    g.drawImage(img, 0, 0);
    const d = g.getImageData(0, 0, c.width, c.height).data;
    const px = (col, row) => [0, 1, 2].map((k) => d[(row * c.width + col) * 4 + k]);
    // Coluna na faixa que o quique descobre × coluna logo depois da borda do painel.
    let n = 0;
    for (let row = 0; row < c.height; row++) if (px(1, row).some((v, k) => Math.abs(v - px(Math.min(c.width - 1, Math.round(x) + 1), row)[k]) > 12)) n++;
    return { linhas: c.height, diferentes: n };
  }, { src: `data:image/png;base64,${png.toString("base64")}`, x: pico.x });
  return { ...pico, ...diferentes };
}

if (p) {
  await p.setViewportSize({ width: 1280, height: 800 });
  await irPara(p, "Carlos");
  await esperaFicha(p, "bubble", 8);
}
await scene(p, "13 modais e painéis: entrada, cascata e interrupção", async (check) => {
  const fechar = async (alvo) => {
    if (alvo.fecha === "Escape") await p.keyboard.press("Escape");
    else await p.locator(alvo.fecha).click();
    await sumiu(p, alvo.raiz);
  };
  const poses = {
    modal: { escala: 0.86, x: () => 0, y: 18, opacidade: 0 },
    config: { escala: 0.94, x: () => 0, y: 12, opacidade: 0 },
    notas: { escala: 1, x: () => 32, y: 0, opacidade: 0 },
    perfil: { escala: 1, x: () => 32, y: 0, opacidade: 0 },
    contatos: { escala: 1, x: (w) => -w, y: 0, opacidade: 1 },
  };
  for (const [chave, alvo] of Object.entries(PAINEIS)) {
    await p.evaluate((n) => window.__mark(`entrar: ${n}`), alvo.nome);
    const quique = chave === "modal" || chave === "contatos" ? await vigiaQuique(p, alvo.sel) : null;
    const q = await vigiaEntrada(p, alvo.sel, alvo.itens);
    await p.locator(alvo.abre).click();
    const e = await q();
    const pose = poses[chave];
    check(e && usa(e, "panel") && e.props.every((k) => k === "transform" || k === "opacity"), `${alvo.nome}: entra com a ficha panel, sem desfoque`, e && { fichas: e.fichas, props: e.props });
    check(e && Math.abs(e.de.escala - pose.escala) < 0.01 && Math.abs(e.de.x - pose.x(e.caixa.w)) < 1.5 && Math.abs(e.de.y - pose.y) < 0.5 && e.de.opacidade === pose.opacidade, `${alvo.nome}: pose inicial (escala ${pose.escala}, y ${pose.y})`, e && { de: e.de, largura: e.caixa.w });
    const blocos = e?.itens.filter(Boolean) ?? [];
    confereCascata(check, alvo.nome, blocos, "panel", { y: 8, escala: 1 }, 6);
    check(blocos.length === e?.itens.length, `${alvo.nome}: todo bloco do conteúdo entra em cascata`, e?.itens.map((x) => x?.nome ?? null));
    // Favoritas abre carregando, sem nada além do X para focar (já era assim): o foco do modal é conferido no "Novo grupo".
    if (chave === "config") check(e?.foco.dentro || (await p.evaluate((s) => !!document.querySelector(s)?.contains(document.activeElement), alvo.sel)), `${alvo.nome}: o foco entra sem esperar a animação`, e?.foco);
    if (quique) {
      const m = await quique();
      if (chave === "modal") check(m.passou.escala > 0.001, "modal: passa do tamanho final e volta (quique)", m);
      else check(m.passou.x > 2, "Nova conversa: passa do lugar e volta (quique)", m);
    }
    await esperaAnims(p, alvo.raiz);
    // Sem rolagem horizontal sobrando na página por causa do que entra de lado.
    check(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${alvo.nome}: a página não ganha rolagem lateral`);
    if (chave === "config") {
      await p.evaluate((itens) => { window.__refez = window.__quando(() => (document.querySelector(".settings-tabs [role=tab][aria-selected=true]")?.textContent.includes("Aparência") ? window.__entrando(itens) : null)); }, alvo.itens);
      await p.getByRole("tab", { name: "Aparência" }).click();
      const refez = await p.evaluate(() => window.__refez);
      check(refez && refez.length === 0, "Configurações: trocar de aba não refaz a cascata", refez);
      await esperaFicha(p, "fast");
    }
    await fechar(alvo);
    check((await p.locator(alvo.raiz).count()) === 0, `${alvo.nome}: fechou`);
  }

  // Fechar no meio da entrada.
  for (const alvo of Object.values(PAINEIS)) {
    await p.evaluate((n) => window.__mark(`interromper: ${n}`), alvo.nome);
    confereInterrupcao(check, alvo.nome, await interrompe(p, alvo));
    await esperaFicha(p, "exit");
  }
  const ultima = p.locator(".message-row .bubble").last();
  await ultima.evaluate((el) => el.setAttribute("data-prova", ""));
  confereInterrupcao(check, "menu da mensagem", await interrompe(p, { sel: MENU, abre: "[data-prova]", fecha: "Escape", clique: true }));
  await esperaFicha(p, "exit");

  // Contatos: sem fresta à esquerda no pico do quique e saída como os outros.
  await p.evaluate(() => window.__mark("fresta dos contatos"));
  const f = await fresta(p);
  check(f.x > 2 && f.diferentes === 0 && !f.vazou, "Nova conversa: no pico do quique nada aparece atrás, à esquerda do painel", f);
  await esperaAnims(p, ".contacts-panel");
  // Modal em cima do painel: fechar o de cima (com "Descartar alterações?") não mexe no de baixo.
  await p.locator(".contacts-panel__row", { hasText: "Novo contato" }).click();
  await p.waitForSelector(".modal__panel");
  check((await entrando(p, ".contacts-panel, .contacts-panel > *")).length === 0, "modal por cima: o painel de baixo não anima");
  await esperaAnims(p, ".modal");
  await p.locator(".modal__panel input").first().fill("Fulano");
  await p.keyboard.press("Escape");
  await p.getByRole("button", { name: "Descartar" }).click();
  await sumiu(p, ".modal");
  check((await p.locator(".modal").count()) === 0 && (await p.locator(".contacts-panel:not([data-closing])").count()) === 1, "descartar fecha só o modal; o painel de baixo fica");
  await exitChecks(p, check, "Nova conversa (voltar)", ".contacts-panel", () => p.locator(PAINEIS.contatos.fecha).click(), { focus: focusIs(p, PAINEIS.contatos.abre) });

  // Reabrir durante a saída: o conteúdo começa do zero, com o foco no lugar.
  for (const [nome, botao, painel, foco] of [
    ["seletor de emoji", '.composer button[aria-label="Emojis"]', ".composer .emoji-picker", ".composer .emoji-picker input"],
    ["modal (novo grupo)", ".contacts-panel__actions > button:first-child", ".modal", ".modal__panel input"],
  ]) {
    if (nome === "modal (novo grupo)") {
      await p.locator(PAINEIS.contatos.abre).click();
      await esperaAnims(p, ".contacts-panel");
    }
    await p.evaluate((n) => window.__mark(`reabrir: ${n}`), nome);
    const focado = () => p.evaluate((s) => !!document.activeElement?.matches(s), foco);
    await p.locator(botao).click();
    await p.waitForSelector(painel);
    await esperaAnims(p, painel);
    check(await focado(), `${nome}: abre com o foco dentro`);
    await p.keyboard.press("Escape");
    await p.waitForTimeout(MOTION.exit.duration * 0.4);
    await p.evaluate((s) => document.querySelector(s).click(), botao);
    await esperaFicha(p, "panel");
    check((await p.locator(painel).count()) === 1 && (await focado()), `${nome}: reaberto durante a saída, o foco volta para o lugar certo`, await p.evaluate(() => document.activeElement?.outerHTML.slice(0, 80)));
    await p.keyboard.press("Escape");
    await sumiu(p, painel);
    check((await p.locator(painel).count()) === 0, `${nome}: o Esc fecha o que foi reaberto`);
  }

  await p.locator(PAINEIS.contatos.fecha).click();
  await esperaFicha(p, "exit");

  // Tela estreita: Notas em tela cheia.
  await p.evaluate(() => window.__mark("notas em tela estreita"));
  check.aoSair(() => p.setViewportSize({ width: 1280, height: 800 }));
  await p.setViewportSize({ width: 600, height: 800 });
  await p.waitForTimeout(150);
  if (!(await p.locator(".chat-pane__notes-toggle").isVisible())) await p.locator(".chat-item", { hasText: "Carlos" }).first().click();
  const q = await vigiaEntrada(p, ".notes", null);
  await p.locator(".chat-pane__notes-toggle").click();
  const e = await q();
  check(e && Math.abs(e.de.x - 32) < 1.5 && usa(e, "panel"), "tela estreita: Notas entra do lado, 32 px", e?.de);
  await exitChecks(p, check, "Notas em tela estreita", ".notes", () => p.locator(PAINEIS.notas.fecha).click());
  await p.setViewportSize({ width: 1280, height: 800 });
  await p.waitForTimeout(150);
}, { principal: true });

// ---------- avisos em pilha (C10) ----------
const pilha = (p) => p.evaluate(() => window.__pilha());
// Relógio dos prazos dos avisos: `Date.now` e os `setTimeout` de 500 ms ou mais só andam com `anda`, para nenhum
// aviso sumir porque a máquina demorou. Os curtos (a saída, de 170 ms) continuam de verdade.
const relogio = (p) => p.evaluate(() => {
  const st = window.setTimeout;
  const ct = window.clearTimeout;
  const now = Date.now;
  let agora = now();
  let seq = 0;
  const fila = new Map();
  window.setTimeout = (fn, ms, ...a) => {
    if (!(ms >= 500)) return st(fn, ms, ...a);
    fila.set(--seq, { em: agora + ms, fn: () => fn(...a) });
    return seq;
  };
  window.clearTimeout = (id) => (id < 0 ? void fila.delete(id) : ct(id));
  Date.now = () => agora;
  window.__anda = (ms) => {
    const fim = agora + ms;
    for (;;) {
      const [prox] = [...fila].filter(([, t]) => t.em <= fim).sort((a, b) => a[1].em - b[1].em);
      if (!prox) break;
      fila.delete(prox[0]);
      agora = prox[1].em;
      prox[1].fn();
    }
    agora = fim;
  };
  window.__relogioReal = () => {
    window.setTimeout = st;
    window.clearTimeout = ct;
    Date.now = now;
    for (const t of fila.values()) st(t.fn, t.em - agora);
  };
});
/** Anda o relógio dos avisos `ms` e dá dois quadros para a tela desenhar o que venceu. */
const anda = (p, ms) => p.evaluate((ms) => { window.__anda(ms); return window.__quadro().then(window.__quadro); }, ms);
/** Espera uma animação aparecer em `sel` (no máximo 2,5 s) e mais um quadro: o React desenha a troca um
 * instante depois do evento, e ler com espera fixa perdia a animação de vez em quando. */
const surge = async (p, sel) => {
  await p.waitForFunction((s) => window.__anims(s).length > 0, sel, { timeout: 2500 }).catch(() => undefined);
  await p.evaluate(() => new Promise((ok) => requestAnimationFrame(ok)));
};
/** Com animações reduzidas, a animação ou transição de .01 ms só anda quando o quadro sai (no Vidro, sem placa
 * de vídeo, leva mais de dois quadros): espera as de `sel` acabarem, no máximo 300 ms. Passou disso, o que
 * continuar parado na pose inicial é defeito. */
const esperaCurtas = (p, sel) => p.evaluate((s) => {
  const curtas = (document.querySelector(s)?.getAnimations({ subtree: true }) ?? []).filter((a) => !(Number(a.effect?.getTiming?.().duration) > 1));
  return Promise.race([Promise.all(curtas.map((a) => a.finished.catch(() => {}))), new Promise((ok) => setTimeout(ok, 300))]).then(() => new Promise((ok) => requestAnimationFrame(ok)));
}, sel);
const assentaAvisos = async (p) => { await p.waitForTimeout(60); await esperaAnims(p, ".toasts"); await p.waitForTimeout(40); };
const emPilha = (a, sentido = 1) => a.every((t, i) => Math.abs(t.y - sentido * i * 9) <= 1 && Math.abs(t.escala - (1 - i * 0.06)) <= 0.01 && Math.abs(t.opacidade - (1 - i * 0.18)) <= 0.01 && (i === 0 ? t.conteudo === 1 : t.conteudo === 0 && t.z < a[i - 1].z) && Math.abs((sentido > 0 ? t.base : t.topo) - (sentido > 0 ? a[0].base : a[0].topo) - sentido * i * 9) <= 1);
const emLista = (a, sentido = 1) => a.every((t, i) => t.escala === 1 && t.opacidade === 1 && t.conteudo === 1 && (i === 0 || (sentido > 0 ? t.topo - a[i - 1].base : a[i - 1].topo - t.base) >= 7));
const soPose = (list) => list.every((x) => x.props.every((k) => k === "transform" || k === "opacity" || (x.el.startsWith("button") && /color/.test(k))));
const forA = (p) => p.mouse.move(900, 600);
const copiar = async (p) => {
  await p.locator(".message-row").last().locator(".bubble").click({ button: "right" });
  await p.getByRole("menuitem", { name: "Copiar", exact: true }).click();
};
const arquivar = async (p, linha) => {
  await p.locator(".chat-item").nth(linha).click({ button: "right" });
  await p.getByRole("menuitem", { name: "Arquivar", exact: true }).click();
};
const ERRO = "O WhatsApp não respondeu a tempo. Confira a conexão do celular com a internet e tente arquivar de novo daqui a pouco.";
const limpaAvisos = async (p) => { await swallowToast(p); await p.waitForFunction(() => !document.querySelector(".toast")); };
// Tira o aviso da frente (ou espera o prazo, com `como` vazio) e lê, no instante em que a saída começa, quem sai e quem avança.
const vigiaSaida = (p) => p.evaluate(() => {
  const frente = document.querySelector(".toast");
  const poses = () => [...document.querySelectorAll(".toast")].map((el) => { const m = new DOMMatrixReadOnly(getComputedStyle(el).transform); return { el, y: m.f, escala: m.a }; });
  const antes = poses();
  window.__saida = new Promise((done) => {
    const t0 = performance.now();
    const o = new MutationObserver(() => {
      if (!frente.hasAttribute("data-closing")) return;
      o.disconnect();
      const em = (el, t) => {
        const a = el.getAnimations().find((x) => x.transitionProperty === "transform");
        if (!a) return null;
        const agora = a.currentTime;
        a.currentTime = t ?? Number(a.effect.getTiming().duration) - 0.01;
        const m = new DOMMatrixReadOnly(getComputedStyle(el).transform);
        a.currentTime = agora;
        return { y: +m.f.toFixed(1), escala: +m.a.toFixed(3), fichas: window.__fichas(a) };
      };
      const resto = antes.slice(1).map((x) => ({ antes: { y: +x.y.toFixed(1), escala: +x.escala.toFixed(3) }, de: em(x.el, 0), ate: em(x.el) }));
      done({ mesmo: frente.isConnected, sai: { ate: em(frente) }, resto, anims: window.__anims(".toasts"), ms: performance.now() - t0 });
    });
    o.observe(document.querySelector(".toasts"), { subtree: true, attributes: true, childList: true });
    window.__st0(() => done(null), 12000);
  });
});
const confereSaida = (check, nome, s, sentido = 1) => {
  check(s?.mesmo, `${nome}: quem sai é o mesmo elemento (não entra de novo)`, s && { mesmo: s.mesmo });
  check(s && Math.abs(s.sai.ate.y + sentido * 12) < 0.5 && usa(s.sai.ate, "exit"), `${nome}: sobe 12 px com a ficha exit`, s?.sai);
  check(s && s.resto.length && s.resto.every((r, i) => r.de && Math.abs(r.de.y - r.antes.y) <= 1 && Math.abs(r.de.escala - r.antes.escala) <= 0.01 && Math.abs(r.ate.y - sentido * i * 9) <= 1 && usa(r.ate, "move")), `${nome}: os de trás avançam um nível ao mesmo tempo, com a ficha move, sem salto`, s?.resto);
  check(s && s.anims.length > 0 && soPose(s.anims), `${nome}: só transform e opacity`, s?.anims);
};

// Sem a permissão, o Chromium sem janela recusa a cópia e o aviso vira erro, que não some sozinho.
const permiteCopiar = (p) => p.context().grantPermissions(["clipboard-read", "clipboard-write"]);

await scene(p, "14 avisos: pilha", async (check) => {
  await permiteCopiar(p);
  await limpaAvisos(p);
  await forA(p);
  const errosAntes = p.errors.length;
  await relogio(p);
  check.aoSair(async () => {
    await limpaAvisos(p);
    await p.evaluate(() => window.__relogioReal());
  });
  // A cena arquiva conversas: no fim desarquiva as que arquivou, para não encolher a lista das próximas passadas.
  const arquivadas = async () => (await p.evaluate(() => fetch("/api/chats").then((x) => x.json()))).filter((c) => c.archived).map((c) => c.jid);
  const jaEram = await arquivadas();
  let falha = true;
  const patch = /\/api\/chats\/[^/]+$/;
  check.aoSair(async () => {
    await p.unroute(patch);
    await p.evaluate(() => document.querySelector(".app").classList.remove("app--call"));
    await p.setViewportSize({ width: 1280, height: 800 });
    for (const jid of (await arquivadas()).filter((j) => !jaEram.includes(j))) {
      await p.evaluate((jid) => fetch(`/api/chats/${encodeURIComponent(jid)}`, { method: "PATCH", headers: { "content-type": "application/json" }, body: JSON.stringify({ archived: false }) }), jid);
    }
    // O 500 do arquivar foi fingido de propósito: só o desta cena, no endereço do PATCH.
    p.errors.splice(errosAntes, Infinity, ...p.errors.slice(errosAntes).filter((e) => !/(status of 500|^500 ).*\/api\/chats\/[^/ ]+$/.test(e)));
  });
  await p.route(patch, (r) => (r.request().method() === "PATCH" && falha ? (falha = false, r.fulfill({ status: 500, json: { error: ERRO } })) : r.fallback()));
  await arquivar(p, 2);
  await p.waitForSelector(".toast--error");
  await assentaAvisos(p);
  const um = await pilha(p);
  check(um.length === 1 && um[0].y === 0 && um[0].escala === 1 && um[0].opacidade === 1 && um[0].papel === "alert", "um aviso só: no lugar de sempre, o erro é alert", um);
  const lugar = um[0].topo;
  await arquivar(p, 3);
  await p.getByRole("button", { name: "Desfazer" }).waitFor();
  await assentaAvisos(p);

  // Terceiro: entra por cima.
  await p.evaluate(() => window.__mark("terceiro aviso"));
  await p.locator(".message-row").last().locator(".bubble").click({ button: "right" });
  await p.getByRole("menuitem", { name: "Copiar", exact: true }).waitFor();
  await p.evaluate(() => {
    window.__chegada = new Promise((done) => {
      const t0 = performance.now();
      const step = () => {
        const el = document.querySelector(".toast[data-new]");
        if (document.querySelectorAll(".toast").length === 3 && el) {
          const a = el.getAnimations().find((x) => x.transitionProperty === "transform");
          let de = null, pico = null;
          if (a) {
            const agora = a.currentTime;
            a.currentTime = 0;
            de = { y: new DOMMatrixReadOnly(getComputedStyle(el).transform).f, opacidade: +getComputedStyle(el).opacity };
            // Quique lido na própria curva (adiantando o relógio da transição): não depende de quantos quadros a máquina dá.
            pico = 0;
            for (let t = 0; t < Number(a.effect.getComputedTiming().endTime); t += 8) { a.currentTime = t; pico = Math.max(pico, new DOMMatrixReadOnly(getComputedStyle(el).transform).f); }
            a.currentTime = agora;
          }
          return done({ de, pico, altura: el.offsetHeight, anims: window.__anims(".toasts") });
        }
        if (performance.now() - t0 > 3000) return done(null);
        requestAnimationFrame(step);
      };
      step();
    });
  });
  await p.getByRole("menuitem", { name: "Copiar", exact: true }).click();
  const c = await p.evaluate(() => window.__chegada);
  check(c?.de && Math.abs(c.de.y + 1.4 * c.altura) < 1 && c.de.opacidade < 0.05, "o novo parte de cima (-140%) e transparente", c?.de);
  const doNovo = c?.anims.filter((x) => x.el === "div.toast" && x.props.includes("transform")) ?? [];
  check(doNovo.filter((x) => usa(x, "panel")).length === 1 && doNovo.filter((x) => usa(x, "move")).length === 2, "o novo entra com panel e os outros dois recuam com move", doNovo);
  check(c && soPose(c.anims), "só transform e opacity animando", c?.anims);
  check(c?.pico > 0.5, "a entrada passa do lugar e volta (quique)", c?.pico);
  await assentaAvisos(p);
  const tres = await pilha(p);
  check(tres.length === 3 && emPilha(tres) && Math.abs(tres[0].topo - lugar) <= 1 && Math.abs(tres[0].meio - 640) <= 1, "o novo na frente no lugar de sempre; os de trás descem 9 px, encolhem e apagam por nível", tres);
  check(tres[2].altura === tres[0].altura && tres[0].texto.includes("copiad"), "o erro de duas linhas, atrás, fica na altura do da frente", tres);

  // Fechada: o que se vê do de trás não aciona botão nenhum; o clique abre a pilha.
  await p.evaluate(() => window.__mark("clique atrás"));
  const atras = await p.evaluate(() => {
    const [frente, segundo] = document.querySelectorAll(".toast");
    const r = segundo.getBoundingClientRect();
    const botoes = [...segundo.querySelectorAll("button")].map((b) => ({ tab: b.tabIndex, clique: getComputedStyle(b).pointerEvents }));
    // Varre a faixa visível (fora das pontas arredondadas): o alvo nunca é um botão.
    const alvos = new Set();
    for (let x = r.x + 30; x < r.right - 30; x += 8) alvos.add(document.elementFromPoint(x, frente.getBoundingClientRect().bottom + 4));
    const tags = [...alvos].map((el) => (el === segundo ? "aviso" : el?.tagName.toLowerCase()));
    [...alvos].find((el) => el === segundo)?.click();
    return { botoes, tags };
  });
  check(atras.botoes.every((b) => b.tab === -1 && b.clique === "none") && atras.tags.join() === "aviso", "atrás, os botões ficam fora do Tab e do clique; a faixa visível é o próprio aviso", atras);
  await assentaAvisos(p);
  const fixa = await pilha(p);
  check(fixa.length === 3 && emLista(fixa) && (await p.getByRole("button", { name: "Desfazer" }).count()) === 1, "clicar no de trás abre a pilha sem acionar o botão dele", fixa);
  await p.mouse.click(900, 600);
  await forA(p);
  await assentaAvisos(p);
  check(emPilha(await pilha(p)), "tocar fora fecha a pilha", await pilha(p));

  // O da frente sai: os outros avançam na hora.
  await p.evaluate(() => window.__mark("fechar o da frente"));
  await vigiaSaida(p);
  await p.evaluate(() => document.querySelector(".toast button[aria-label='Fechar aviso']").click());
  confereSaida(check, "fechar o da frente", await p.evaluate(() => window.__saida));
  await assentaAvisos(p);
  const dois = await pilha(p);
  check(dois.length === 2 && emPilha(dois) && Math.abs(dois[0].topo - lugar) <= 1, "o seguinte vira o da frente, no lugar de sempre", dois);

  // Mouse em cima: lista aberta e tempo parado.
  await copiar(p);
  await forA(p);
  await assentaAvisos(p);
  await p.evaluate(() => window.__mark("abrir com o mouse"));
  // O que anima na pilha no instante em que ela abre (ou fecha).
  const vigiaPilha = (aberta) => p.evaluate((aberta) => {
    window.__move = window.__quando(() => {
      if (!!document.querySelector(".toasts[data-open]") !== aberta) return null;
      const a = window.__anims(".toasts").filter((x) => x.el === "div.toast" && x.props.includes("transform"));
      return a.length ? a : null;
    });
  }, aberta);
  const moveu = async () => (await p.evaluate(() => window.__move)) ?? [];
  // O "copiada" já gastou 1 s do prazo (4 s) quando o mouse chega: é o que prova a retomada depois.
  await anda(p, 1000);
  const frente = await p.locator(".toast").first().boundingBox();
  await vigiaPilha(true);
  await p.mouse.move(frente.x + 60, frente.y + frente.height / 2);
  const abrindo = await moveu();
  check(abrindo.length > 0 && abrindo.every((x) => usa(x, "fast")), "a pilha abre com a ficha fast", abrindo);
  await assentaAvisos(p);
  const lista = await pilha(p);
  check(lista.length === 3 && emLista(lista) && Math.abs(lista[0].topo - lugar) <= 1, "mouse em cima: todos em escala 1, um abaixo do outro, sem sobreposição", lista);
  await p.waitForTimeout(8500); // mais que o prazo mais longo (8 s do "Desfazer")
  await anda(p, 8500);
  check((await p.locator(".toast:not([data-closing])").count()) === 3, "com o mouse em cima o tempo não corre");
  const desfazer = await p.getByRole("button", { name: "Desfazer" }).boundingBox();
  await p.mouse.move(desfazer.x + desfazer.width / 2, desfazer.y + desfazer.height / 2, { steps: 8 });
  check((await p.locator(".toasts[data-open]").count()) === 1, "atravessar o vão entre os avisos não fecha a pilha");
  await p.mouse.down();
  await p.mouse.up();
  await p.waitForTimeout(80);
  check((await p.locator(".toasts[data-open]").count()) === 1, "o lugar do aviso que saiu não fecha a pilha enquanto os outros sobem");
  await p.waitForFunction(() => document.querySelector(".toast span").textContent.includes("desarquivada"));
  await assentaAvisos(p);
  const desfeito = await pilha(p);
  check(desfeito.length === 3 && emLista(desfeito), "Desfazer de um aviso de trás funciona com a pilha aberta; o aviso novo entra e ela continua aberta", desfeito);
  await vigiaPilha(false);
  await forA(p);
  const fechando = await moveu();
  check(fechando.length > 0 && fechando.every((x) => usa(x, "fast")), "tirar o mouse: a pilha volta com a ficha fast", fechando);
  await assentaAvisos(p);
  check(emPilha(await pilha(p)), "tirar o mouse: pilha de novo", await pilha(p));
  // O tempo retoma de onde parou: faltavam 3 s ao "copiada" (do meio); o da frente, novo, tem o prazo inteiro.
  await anda(p, 2900);
  const antesDoPrazo = await p.locator(".toast:not([data-closing])").count();
  await anda(p, 200);
  await p.waitForFunction(() => document.querySelectorAll(".toast").length === 2, null, { timeout: 5000 });
  check(antesDoPrazo === 3 && (await pilha(p))[0].texto.includes("desarquivada"), "ao sair, o tempo retoma: o primeiro some pelo que faltava do prazo dele", { antesDoPrazo, frente: (await pilha(p))[0].texto });
  await assentaAvisos(p);
  await vigiaSaida(p);
  await anda(p, 8000);
  confereSaida(check, "o da frente some pelo prazo", await p.evaluate(() => window.__saida));
  await anda(p, 60_000);
  await assentaAvisos(p);
  const erro = await pilha(p);
  check(erro.length === 1 && erro[0].papel === "alert" && erro[0].y === 0, "o erro continua até ser fechado", erro);

  // Teclado: Tab chega ao botão do da frente, a pilha abre e os de trás entram na ordem.
  await p.evaluate(() => window.__mark("teclado"));
  await arquivar(p, 3);
  await p.getByRole("button", { name: "Desfazer" }).waitFor();
  await forA(p);
  await assentaAvisos(p);
  await p.evaluate(() => {
    const box = document.querySelector(".toasts");
    [...document.querySelectorAll('button, a[href], input, textarea, select, [tabindex]:not([tabindex="-1"])')]
      .filter((el) => !box.contains(el) && !el.disabled && !el.closest("[inert]") && el.getClientRects().length && box.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_PRECEDING)
      .at(-1).focus();
  });
  const foco = () => p.evaluate(() => { const a = document.activeElement; return { aviso: [...document.querySelectorAll(".toast")].indexOf(a.closest(".toast")), botao: a.getAttribute("aria-label") ?? a.textContent, aberta: !!document.querySelector(".toasts[data-open]") }; });
  await p.keyboard.press("Tab");
  const t1 = await foco();
  check(t1.aviso === 0 && t1.botao === "Desfazer" && t1.aberta, "Tab chega ao Desfazer do da frente e a pilha abre", t1);
  await p.keyboard.press("Tab");
  await p.keyboard.press("Tab");
  const t2 = await foco();
  check(t2.aviso === 1 && t2.aberta, "com a pilha aberta, o Tab segue para o aviso de trás", t2);
  await assentaAvisos(p);
  check(emLista(await pilha(p)), "foco de teclado: lista aberta", await pilha(p));
  await p.keyboard.press("Enter"); // fecha o erro
  await p.waitForFunction(() => document.querySelectorAll(".toast").length === 1);
  await assentaAvisos(p);
  check((await p.locator(".toasts[data-open]").count()) === 0, "o aviso com o foco saiu: a pilha não fica presa aberta");
  await limpaAvisos(p);

  // Quarto aviso com três na tela: o mais antigo sai por trás.
  await p.evaluate(() => window.__mark("quarto aviso"));
  for (let i = 0; i < 3; i++) await copiar(p);
  await forA(p);
  await assentaAvisos(p);
  await p.evaluate(() => { window.__quarto = window.__quando(() => (document.querySelector(".toast[data-closing]") ? window.__pilha() : null)); });
  await copiar(p);
  const quatro = (await p.evaluate(() => window.__quarto)) ?? [];
  check(quatro.length === 4 && quatro.filter((t) => t.saindo).length === 1 && quatro[3].saindo && quatro[3].z < quatro[1].z, "o quarto tira o mais antigo, que sai atrás dos outros", quatro);
  await sumiu(p, ".toast[data-closing]");
  await assentaAvisos(p);
  const depois = await pilha(p);
  check(depois.length === 3 && emPilha(depois), "e ficam três em pilha", depois);
  await limpaAvisos(p);

  // Chamada em andamento: pilha no rodapé, espelhada.
  await p.evaluate(() => window.__mark("rodapé"));
  await p.evaluate(() => document.querySelector(".app").classList.add("app--call"));
  for (let i = 0; i < 2; i++) await copiar(p);
  await forA(p);
  await assentaAvisos(p);
  await p.locator(".message-row").last().locator(".bubble").click({ button: "right" });
  // Lido no instante em que o terceiro existe: antes disso `[data-new]` ainda é o segundo, que só recua.
  await p.evaluate(() => {
    window.__baixo = window.__quando(() => {
      if (document.querySelectorAll(".toast:not([data-closing])").length !== 3) return null;
      const el = document.querySelector(".toast[data-new]");
      const a = el?.getAnimations().find((x) => x.transitionProperty === "transform");
      if (!a) return null;
      const agora = a.currentTime;
      a.currentTime = 0;
      const y = new DOMMatrixReadOnly(getComputedStyle(el).transform).f;
      a.currentTime = agora;
      return { y, altura: el.offsetHeight };
    });
  });
  await p.getByRole("menuitem", { name: "Copiar", exact: true }).click();
  const baixo = await p.evaluate(() => window.__baixo);
  check(baixo && Math.abs(baixo.y - 1.4 * baixo.altura) < 1, "no rodapé o novo entra por baixo", baixo);
  await assentaAvisos(p);
  const rodape = await pilha(p);
  check(rodape.length === 3 && emPilha(rodape, -1) && rodape[0].base > 700, "no rodapé os de trás ficam acima do da frente", rodape);
  await vigiaSaida(p);
  await p.evaluate(() => document.querySelector(".toast button[aria-label='Fechar aviso']").click());
  confereSaida(check, "rodapé, fechar o da frente", await p.evaluate(() => window.__saida), -1);
  await assentaAvisos(p);
  const base = await p.locator(".toast").first().boundingBox();
  await p.mouse.move(base.x + 60, base.y + base.height / 2);
  await assentaAvisos(p);
  check(emLista(await pilha(p), -1), "no rodapé a lista abre para cima", await pilha(p));
  await forA(p);
  await limpaAvisos(p);
  await p.evaluate(() => document.querySelector(".app").classList.remove("app--call"));

  // Tela estreita.
  await p.evaluate(() => window.__mark("tela estreita"));
  for (let i = 0; i < 3; i++) await copiar(p);
  await p.setViewportSize({ width: 600, height: 800 });
  await p.mouse.move(300, 700);
  await assentaAvisos(p);
  const estreita = await pilha(p);
  check(estreita.length === 3 && emPilha(estreita) && estreita.every((t) => t.x >= 0 && t.direita <= 600), "tela estreita: a mesma pilha, dentro da tela", estreita);
  await limpaAvisos(p);
}, { principal: true });

// ---------- microinterações (cenário 9) ----------
// Só animam na troca feita com a tela aberta; nada aqui pode rodar ao abrir a conversa ou a tela.
const update = (p, m) => p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:update", { detail: m })), m);
const script = (list) => list.filter((x) => !x.css);
if (p) {
  await p.route("**/star", (r) => r.fulfill({ json: { message: null, synced: true } }));
  await p.locator(".chat-item", { hasText: "Mariana" }).first().click();
  await p.waitForSelector(".message-row");
  await esperaFicha(p, "bubble", 8);
  jid = (await p.evaluate(() => fetch("/api/chats").then((x) => x.json()))).find((c) => c.name.startsWith("Mariana")).jid;
}

const ENVIAR = ".composer button[type=submit]";

await scene(p, "9 microinterações · enviar e microfone", async (check) => {
  const field = p.locator("textarea").first();
  check((await anims(p, ".composer")).length === 0, "conversa aberta: nada animando no campo de resposta");
  await p.evaluate(() => window.__mark("digitar a primeira letra"));
  const quique = await vigiaQuique(p, ENVIAR);
  // Primeiro quadro do giro do ícone e o que anima no campo, lidos no instante em que o giro existe.
  const vigiaGiro = (svg) => p.evaluate((svg) => {
    window.__giro = window.__quando(() => (document.querySelector(svg)?.getAnimations().length ? { quadro: window.__primeiro(svg), anims: window.__anims(".composer") } : null));
  }, svg);
  const girou = async () => (await p.evaluate(() => window.__giro)) ?? { quadro: null, anims: [] };
  await vigiaGiro(`${ENVIAR} > svg`);
  await field.pressSequentially("O");
  const ida = await girou();
  const giro = ida.quadro;
  const a = script(ida.anims);
  check(a.some((x) => /^button/.test(x.el) && x.props.includes("transform") && usa(x, "detail")), "primeira letra: o botão Enviar entra com quique (ficha detail)", a);
  check(a.some((x) => /^svg/.test(x.el) && x.props.includes("transform") && usa(x, "detail")), "o ícone do Enviar gira com a ficha detail", a);
  check(giro && giro.graus === -90 && giro.escala === 0.5 && giro.opacidade === 0, "o ícone parte de -90°, escala .5 e invisível", giro);
  check(a.every((x) => x.props.every((k) => ALLOWED.includes(k))), "só transform, opacity, clip-path e filter", a);
  check((await p.locator(ENVIAR).count()) === 1 && (await p.locator(".composer__mic").count()) === 0, "um botão só no fim (enviar no lugar do microfone)");
  const q = await quique();
  check(q.passou.escala > 0.005, "o botão Enviar passa do tamanho final e volta", q);
  await esperaFicha(p, "detail");
  await p.evaluate(() => window.__mark("continuar digitando"));
  await field.pressSequentially("k, confirmado", { delay: 25 });
  check(script(await anims(p, ".composer")).length === 0, "continuar digitando não anima o botão de novo (sem piscar por tecla)");
  await p.evaluate(() => window.__mark("apagar tudo"));
  await vigiaGiro(".composer__mic > svg");
  await field.fill("");
  const vinda = await girou();
  const volta = vinda.quadro;
  const b = script(vinda.anims);
  check(b.length === 1 && /^svg/.test(b[0].el) && usa(b[0], "fast"), "campo vazio: só o ícone do microfone gira, com a ficha fast (sem quique no botão)", b);
  check(volta && volta.graus === 90 && volta.escala === 0.5 && volta.opacidade === 0, "o microfone volta girando ao contrário (parte de +90°)", volta);
  await esperaFicha(p, "fast");
  check((await anims(p, ".composer")).length === 0, "nenhuma animação sobrando");

  // Rascunho salvo: a lista lê o `localStorage` uma vez só, então ele entra antes de o app carregar, numa página à parte.
  const carlos = (await p.evaluate(() => fetch("/api/chats").then((x) => x.json()))).find((c) => c.name.startsWith("Carlos")).jid;
  const r = await open("rascunho", { storage: { [`inbox:draft:${carlos}`]: "texto" } });
  try {
    await vigiaNada(r, ".composer", true);
    await openChat(r, "Carlos");
    await r.waitForSelector(ENVIAR);
    await r.waitForTimeout(300);
    // O anel de foco (cor e sombra) não conta: o que não pode é o campo se mexer ou esmaecer.
    const animou = (await viu(r)).filter((x) => x.props.some((k) => ALLOWED.includes(k)));
    const campo = { texto: await r.locator(".composer textarea").inputValue(), enviar: await r.locator(ENVIAR).count(), mic: await r.locator(".composer__mic").count() };
    check(animou.length === 0 && campo.texto === "texto" && campo.enviar === 1 && campo.mic === 0, "conversa com rascunho: abre com o Enviar já no lugar, sem animar o campo", { ...campo, animou: animou.slice(0, 5) });
    p.errors.push(...r.errors);
  } finally {
    await close(r);
  }
});

await scene(p, "9 microinterações · reação, favorita e fixada", async (check) => {
  const m = message(jid, `REACT-${seq}`, "Pode reagir a esta mensagem.");
  await p.evaluate((m) => window.dispatchEvent(new CustomEvent("inbox:message", { detail: m })), m);
  await esperaFicha(p, "bubble");
  await p.evaluate(() => window.__mark("reação nova"));
  const one = { ...m, reactions: [{ emoji: "👍", fromMe: false, name: "Mariana" }] };
  await update(p, one);
  await surge(p, ".reactions");
  const a = script(await anims(p, ".reactions"));
  check(a.length === 1 && a[0].props.includes("transform") && usa(a[0], "detail"), "a reação nova quica", a);
  await esperaFicha(p, "detail");
  check((await anims(p, ".reactions")).length === 0, "reação: nenhuma animação sobrando");
  await update(p, { ...one, reactions: [...one.reactions, { emoji: "❤️", fromMe: true, name: "Você" }] });
  await surge(p, ".reactions");
  const b = script(await anims(p, ".reactions"));
  check(b.length === 1, "segunda reação: só a nova quica, a que já estava fica parada", b);
  await esperaFicha(p, "detail");

  await p.evaluate(() => window.__mark("favoritar"));
  await p.locator(".bubble", { hasText: "Pode reagir a esta mensagem." }).click({ button: "right" });
  await p.evaluate(() => { window.__estrela = window.__quando(() => { const a = window.__anims(".bubble__star"); return a.length ? a : null; }); });
  await p.getByRole("menuitem", { name: "Favoritar" }).click();
  const c = script((await p.evaluate(() => window.__estrela)) ?? []);
  check(c.length === 1 && c[0].props.includes("transform") && usa(c[0], "detail"), "a estrela da mensagem favoritada quica", c);
  await esperaFicha(p, "detail");
  await swallowToast(p);

  await p.evaluate(() => window.__mark("fixar conversa"));
  const chats = await p.evaluate(() => fetch("/api/chats").then((x) => x.json()));
  const shown = await p.locator(".chat-item").allInnerTexts();
  const target = chats.find((c) => !c.pinnedAt && c.jid !== jid && shown.some((t) => t.includes(c.name)));
  const flags = await p.locator(".chat-item__flag").count();
  await p.evaluate((n) => { window.__alfinete = window.__quando(() => (document.querySelectorAll(".chat-item__flag").length > n ? window.__anims(".chat-item__flag") : null)); }, flags);
  await p.evaluate((chat) => window.__sse.chat(chat), { ...target, pinnedAt: Date.now() });
  const d = script((await p.evaluate(() => window.__alfinete)) ?? []);
  check((await p.locator(".chat-item__flag").count()) === flags + 1 && d.length === 1 && usa(d[0], "detail"), "o alfinete da conversa fixada agora quica (os outros não)", { d, antes: flags, depois: await p.locator(".chat-item__flag").count(), alvo: target?.name });
  await esperaFicha(p, "detail");
  await p.evaluate((chat) => window.__sse.chat(chat), target);
  await esperaFicha(p, "move");
});

await scene(p, "9 microinterações · aba, selo de conexão e anexo", async (check) => {
  await p.getByLabel("Abrir configurações").click();
  await p.waitForSelector(".drawer__panel--settings");
  await settle(p, ".drawer");
  check(script(await anims(p, ".drawer__body")).length === 0, "abrir as Configurações não anima o conteúdo da aba em separado");
  await p.evaluate(() => window.__mark("trocar de aba"));
  await p.evaluate(() => { window.__aba = window.__quando(() => { const a = window.__anims(".drawer__body").filter((x) => !x.css); return a.length ? a : null; }); });
  await p.getByRole("tab", { name: "Aparência" }).click();
  const a = (await p.evaluate(() => window.__aba)) ?? [];
  check(a.some((x) => /drawer__body/.test(x.el) && x.props.includes("opacity") && usa(x, "fast")), "trocar de aba: o conteúdo entra com a ficha fast", a);
  await esperaFicha(p, "fast");
  await p.keyboard.press("Escape");
  await esperaFicha(p, "exit");
  await p.evaluate(() => window.__framesStart());

  await p.evaluate(() => window.__mark("selo de conexão"));
  const { connection } = await p.evaluate(() => fetch("/api/state").then((x) => x.json()));
  check((await anims(p, ".pill")).length === 0, "selo de conexão parado enquanto nada muda");
  await p.evaluate(() => { window.__pill = window.__quando(() => { const a = window.__anims(".pill").filter((x) => !x.css); return a.length ? a : null; }); });
  await p.evaluate((c) => window.__sse.connection(c), { ...connection, status: "reconectando" });
  const b = (await p.evaluate(() => window.__pill)) ?? [];
  check(b.length >= 1 && b.every((x) => x.props.every((k) => ALLOWED.includes(k)) && usa(x, "fast")), "o selo dá um toque quando o estado da conexão muda", b);
  await esperaFicha(p, "fast");
  await p.evaluate((c) => window.__sse.connection(c), { ...connection, status: "conectado" });
  await esperaFicha(p, "fast");

  await p.evaluate(() => window.__mark("anexo na bandeja"));
  await p.evaluate(() => { window.__anexo = window.__quando(() => { const a = window.__anims(".attachment").filter((x) => x.css); return a.length ? a : null; }); });
  await p.locator(".composer input[type=file]").setInputFiles({ name: "voucher.png", mimeType: "image/png", buffer: PNGS["IMG-PAISAGEM"] });
  const c = (await p.evaluate(() => window.__anexo)) ?? [];
  check(c.some((x) => x.css && x.nome === "motion-pop-in" && usa(x, "fast")), "o anexo entra na bandeja animado", c);
  await esperaFicha(p, "fast");
  await p.locator(".attachment button").last().click();
  await sumiu(p, ".attachment");
  check((await p.locator(".attachment").count()) === 0, "anexo tirado da bandeja (nada foi enviado)");
  // Barra de gravação e telas vazias: aqui só a regra; a gravação de verdade é a cena 15.
  const rules = await p.evaluate(() => ["recording", "empty"].map((cls) => { const el = document.body.appendChild(Object.assign(document.createElement("div"), { className: cls })); const n = getComputedStyle(el).animationName; el.remove(); return n; }));
  check(rules.join() === "motion-rise-in,motion-fade-in", "barra de gravação sobe e telas vazias esmaecem", rules);
});

// ---------- cena 15: campo de mensagem ----------
const arquivos = (n) => Array.from({ length: n }, (_, i) => ({ name: `foto-${i + 1}.png`, mimeType: "image/png", buffer: PNGS["IMG-PAISAGEM"] }));
const anexar = (p, n) => p.locator(".composer input[type=file]").setInputFiles(arquivos(n));
/** Animações de `sel` no quadro em que aparecem `n` deles (antes de o roteiro conseguir perguntar). Chame antes da ação. */
const nasce = async (p, sel, n = 1) => {
  await p.evaluate(({ sel, n }) => {
    window.__nasce = new Promise((done) => {
      const ler = () => {
        const els = [...document.querySelectorAll(sel)];
        if (els.length < n) return false;
        done(els.map((el) => el.getAnimations().map((a) => ({ nome: a.animationName ?? "script", atraso: a.effect.getTiming().delay, props: window.__props(a), fichas: window.__fichas(a) }))[0] ?? null));
        return true;
      };
      const observer = new MutationObserver(() => ler() && observer.disconnect());
      observer.observe(document.body, { subtree: true, childList: true });
      setTimeout(() => done(null), 8000);
    });
  }, { sel, n });
  return () => p.evaluate(() => window.__nasce);
};
const soMovimento = (a) => a?.props.every((k) => k === "transform" || k === "opacity");
const caixaDe = (p, sel) => p.locator(sel).evaluate((el) => { const r = el.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; });
const noMesmoLugar = (a, b, folga = 1.5) => !!a && !!b && near(a, b, folga);
// Pelo evento, não pelo ponteiro: a barra de ações que aparece no hover fica por cima de balão estreito.
const menuDaUltima = (p) => p.locator(".message-row .bubble").last().evaluate((el) => {
  const r = el.getBoundingClientRect();
  el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.x + 8, clientY: r.y + 8 }));
});
const responder = async (p) => {
  await menuDaUltima(p);
  await p.getByRole("menuitem", { name: "Responder", exact: true }).click();
};
const selecionar = async (p) => {
  await menuDaUltima(p);
  await p.getByRole("menuitem", { name: "Selecionar mensagens" }).click();
};
const gravar = async (p) => {
  await p.locator(".composer__mic").click();
  await p.waitForSelector(".recording");
};
const semSobras = (p) => p.evaluate(() => document.querySelectorAll(".chat-pane [data-closing], .chat-pane [inert]").length);

/** Sai "de onde está" uma barra que dá o lugar a outra: mesmo lugar, ficha exit, sem clique e sem salto. */
async function confereBarra(p, check, nome, sel, como, folga, texto) {
  await esperaAnims(p, sel);
  const antes = await caixaDe(p, sel);
  // O campo é medido pelo observador, quando a barra começa a sair: enviar a gravação espera o gravador parar,
  // e medir logo depois do clique chegava antes disso em passada lenta.
  const r = await exitChecks(p, check, nome, sel, como, { texto, caixa: true, campo: "#composer-text" });
  const durante = r.caixa;
  check(noMesmoLugar(antes, durante, folga), `${nome}: sai do mesmo lugar onde estava`, { antes, durante });
  check(r.campo === true, `${nome}: o campo já está de volta e recebe clique durante a saída`, r.campo);
  return r;
}

await scene(p, "15 campo de mensagem: bandeja, gravação, resposta e seleção", async (check) => {
  jid = await irPara(p, "Mariana");
  await esperaFicha(p, "bubble", 8);
  await esperaAnims(p, ".chat-pane");

  // Bandeja: três de uma vez entram em cascata.
  await p.evaluate(() => window.__mark("anexar três"));
  const lidos = await nasce(p, ".attachment", 3);
  await anexar(p, 3);
  const entrada = await lidos();
  check(entrada?.length === 3 && entrada.every((a) => a?.nome === "motion-pop-in" && usa(a, "fast") && soMovimento(a)), "três anexos: cada um com motion-pop-in e a ficha fast", entrada);
  check(entrada?.map((a) => a?.atraso).join() === [0, 1, 2].map((i) => i * STAGGER.item).join(), `três anexos: cascata de ${STAGGER.item} ms`, entrada?.map((a) => a?.atraso));
  await settle(p, ".attachments");
  // Um que chega sozinho não espera a vez dos outros.
  const um = await nasce(p, ".attachment", 4);
  await anexar(p, 1);
  const sozinho = await um();
  check(sozinho?.[3]?.atraso === 0, "um anexo sozinho entra sem atraso", sozinho?.[3]);
  await settle(p, ".attachments");

  const tirar = (i) => p.locator(".attachment").nth(i).getByRole("button", { name: /^Remover/ }).click();
  const marcar = (i) => p.locator(".attachment").nth(i).evaluate((el) => { el.dataset.t = "sai"; });
  await marcar(1);
  await saidaSemQuique(p, check, "anexo tirado", '.attachment[data-t="sai"]', () => tirar(1), 0.9);
  check((await p.locator(".attachment").count()) === 3, "o anexo tirado some da bandeja");
  await marcar(1);
  await exitChecks(p, check, "anexo", '.attachment[data-t="sai"]', () => tirar(1));
  // Tirar um enquanto outro entra: cada um no seu movimento.
  const junto = await nasce(p, ".attachment:not([data-closing])", 2);
  await tirar(0);
  await anexar(p, 1);
  await junto();
  await esperaFicha(p, "fast");
  await sumiu(p, ".attachment[data-closing]");
  check((await p.locator(".attachment").count()) === 2 && (await semSobras(p)) === 0, "tirar e anexar em seguida: ficam dois, sem sobra", await p.locator(".attachment").count());
  await tirar(0);
  await sumiu(p, ".attachment[data-closing]");
  await exitChecks(p, check, "último anexo (a bandeja toda)", ".attachments", () => tirar(0));
  check((await p.locator(".attachments").count()) === 0, "a bandeja vazia some");

  // Virar figurinha troca o arquivo do mesmo anexo: ele não pode sair e entrar outro.
  await anexar(p, 1);
  await settle(p, ".attachments");
  await p.evaluate(() => {
    const visto = window.__figurinha = { max: 0, saindo: 0 };
    const olha = () => { visto.max = Math.max(visto.max, document.querySelectorAll(".attachment").length); visto.saindo = Math.max(visto.saindo, document.querySelectorAll(".attachment[data-closing]").length); };
    window.__olhaFigurinha = new MutationObserver(olha);
    window.__olhaFigurinha.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["data-closing"] });
    olha();
  });
  await p.getByRole("button", { name: /^Virar figurinha/ }).click();
  await p.locator(".attachment__name", { hasText: "Figurinha" }).waitFor();
  await p.waitForTimeout(MOTION.exit.duration + FOLGA);
  const figurinha = await p.evaluate(() => { window.__olhaFigurinha.disconnect(); return window.__figurinha; });
  check(figurinha.max === 1 && figurinha.saindo === 0, "virar figurinha não duplica o anexo", figurinha);
  await tirar(0);
  await sumiu(p, ".attachments");

  // Resposta: entra, sai no X em 170 ms.
  await p.evaluate(() => window.__mark("responder"));
  const barra = await nasce(p, ".reply-bar");
  await responder(p);
  const r = await barra();
  check(r?.[0]?.nome === "motion-rise-in" && usa(r[0], "fast") && soMovimento(r[0]), "barra de resposta: sobe com a ficha fast", r);
  await settle(p, ".reply-bar");
  await exitChecks(p, check, "barra de resposta (X)", ".reply-bar", () => p.getByRole("button", { name: "Cancelar resposta" }).click());
  // Digitar durante a saída.
  await responder(p);
  await settle(p, ".reply-bar");
  // Digita no instante em que a barra começa a sair.
  const durante = await p.evaluate(async () => {
    const saida = window.__quando(() => {
      if (!document.querySelector(".reply-bar[data-closing]")) return null;
      const t = document.querySelector("#composer-text");
      t.focus();
      document.execCommand("insertText", false, "Já digitando");
      return { saindo: !!document.querySelector(".reply-bar[data-closing]"), texto: t.value };
    });
    document.querySelector('[aria-label="Cancelar resposta"]').click();
    return (await saida) ?? {};
  });
  check(durante.saindo && durante.texto === "Já digitando", "o campo aceita texto enquanto a barra sai", durante);
  await p.locator("#composer-text").fill("");
  await sumiu(p, ".reply-bar");

  // Responder e enviar: a mensagem aparece na hora e a conversa não desce uma segunda vez.
  await p.evaluate(() => window.__mark("responder e enviar"));
  await responder(p);
  await p.locator("#composer-text").fill("Resposta um");
  await settle(p, ".composer");
  const alturaBarra = (await caixaDe(p, ".reply-bar")).h;
  const linhasAntes = await p.locator(".message-row").count();
  await p.evaluate((n) => {
    window.__envio = new Promise((done) => {
      const t0 = performance.now();
      const alturas = [];
      let apareceu = null;
      const step = () => {
        const t = performance.now() - t0;
        if (document.querySelectorAll(".message-row").length > n) {
          apareceu ??= Math.round(t);
          alturas.push(document.querySelector(".messages").clientHeight);
        }
        if (t < 800) return requestAnimationFrame(step);
        done({ apareceu, alturas: [...new Set(alturas)], barra: document.querySelectorAll(".reply-bar").length });
      };
      requestAnimationFrame(step);
    });
  }, linhasAntes);
  await p.locator("#composer-text").press("Enter");
  const envio = await p.evaluate(() => window.__envio);
  noPrazo(check, envio.apareceu !== null && envio.apareceu <= 100 + 2 * FRAME_MAX, "responder e enviar: a mensagem aparece na hora", envio);
  check(envio.alturas.length > 0 && envio.barra === 0 && Math.max(...envio.alturas) - Math.min(...envio.alturas) <= 2, "a barra fecha junto com o envio: a conversa não muda de altura uma segunda vez", { ...envio, alturaBarra });
  await p.waitForTimeout(1800);
  await responder(p);
  await p.locator("#composer-text").fill("Duas");
  const linhas2 = await p.locator(".message-row").count();
  await p.locator("#composer-text").press("Enter");
  await p.locator("#composer-text").fill("Segunda em seguida");
  await p.evaluate((n) => {
    let tecla;
    addEventListener("keydown", () => { tecla = performance.now(); }, { capture: true, once: true });
    window.__segunda = window.__quando(() => (tecla && document.querySelectorAll(".message-row").length >= n ? { ms: Math.round(performance.now() - tecla) } : null));
  }, linhas2 + 2);
  await p.locator("#composer-text").press("Enter");
  const segunda = await p.evaluate(() => window.__segunda);
  check((await p.locator(".message-row").count()) === linhas2 + 2, "duas mensagens seguidas com Enter: a segunda não espera a barra", await p.locator(".message-row").count());
  noPrazo(check, !!segunda && segunda.ms <= MOTION.exit.duration, "a segunda mensagem aparece antes do tempo de uma saída", segunda);
  await p.waitForTimeout(1800);

  // Resposta e anexo abertos não passam para a outra conversa.
  await responder(p);
  await anexar(p, 2);
  await p.waitForSelector(".attachment");
  await irPara(p, "Carlos");
  check((await p.locator(".reply-bar, .attachment").count()) === 0 && (await semSobras(p)) === 0, "trocar de conversa: nada fica preso na nova", await semSobras(p));
  await irPara(p, "Mariana");
  await p.waitForSelector(".attachment");
  while (await p.locator(".attachment").count()) { await tirar(0); await sumiu(p, ".attachment[data-closing]"); }

  // Seleção.
  await p.evaluate(() => window.__mark("seleção"));
  await esperaAnims(p, ".chat-pane");
  const itens = await nasce(p, ".selection-bar > *");
  await selecionar(p);
  const sel = await itens();
  check(sel?.length >= 3 && sel.every((a) => a?.nome === "motion-rise-in" && usa(a, "fast") && soMovimento(a)), "barra de seleção: o conteúdo sobe com a ficha fast", sel);
  await settle(p, ".selection-bar");
  const contagem = await p.locator(".selection-bar__count").textContent();
  const saida = await confereBarra(p, check, "barra de seleção", ".selection-bar", () => p.getByRole("button", { name: "Cancelar seleção" }).click(), undefined, ".selection-bar__count");
  check(saida.texto === contagem, "a barra sai mostrando a contagem que mostrava", { contagem, naSaida: saida.texto });

  // Gravação (microfone fingido pelo Chromium).
  await p.evaluate(() => window.__mark("gravação"));
  await esperaAnims(p, ".chat-pane");
  const rec = await nasce(p, ".recording");
  await gravar(p);
  const g = await rec();
  check(g?.[0]?.nome === "motion-rise-in" && usa(g[0], "fast") && soMovimento(g[0]), "barra de gravação: sobe com a ficha fast", g);
  await p.waitForTimeout(1200);
  await p.evaluate(() => window.__framesStart());
  const tempo = await p.locator(".recording__time").textContent();
  const descarte = await confereBarra(p, check, "gravação descartada", ".recording", () => p.getByRole("button", { name: "Descartar gravação (Esc)" }).click(), undefined, ".recording__time");
  check(tempo !== "0:00" && descarte.texto === tempo, "a gravação esmaece mostrando o tempo que tinha", { tempo, tempoSaindo: descarte.texto });
  // Enviar o áudio.
  check.aoSair(() => p.unroute("**/send-media"));
  await p.route("**/send-media", async (route) => {
    const chats = await p.evaluate(() => fetch("/api/chats").then((x) => x.json()));
    await route.fulfill({ json: chats.find((c) => c.jid === jid) });
  });
  await gravar(p);
  await p.waitForTimeout(1200);
  await p.evaluate(() => window.__framesStart());
  // Enviando, o ícone do botão vira o indicador (2 px mais estreito) antes de a barra sair: folga de 3 px.
  await confereBarra(p, check, "gravação enviada", ".recording", () => p.locator(".composer > .bt-button:last-child").click(), 3);

  // Tela estreita.
  const tela = p.viewportSize();
  check.aoSair(() => p.setViewportSize(tela));
  await p.setViewportSize({ width: 390, height: 800 });
  await p.evaluate(() => window.__mark("tela estreita"));
  await p.waitForTimeout(300);
  await gravar(p);
  await p.waitForTimeout(700);
  await p.evaluate(() => window.__framesStart());
  await confereBarra(p, check, "gravação em tela estreita", ".recording", () => p.getByRole("button", { name: "Descartar gravação (Esc)" }).click());
  // Estreitar a janela deixa a conversa acima do fim: volta para lá antes de abrir o menu da última mensagem.
  await p.locator(".messages").evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await p.waitForTimeout(300);
  await selecionar(p);
  await settle(p, ".selection-bar");
  await confereBarra(p, check, "seleção em tela estreita", ".selection-bar", () => p.getByRole("button", { name: "Cancelar seleção" }).click());
  await p.setViewportSize(tela);
  await p.waitForTimeout(300);
  await swallowToast(p);
}, { principal: true, info: true });

// ---------- faixa de chamada: o servidor de teste não faz chamadas; a tela recebe os eventos fingidos ----------
await scene(p, "15b faixa de chamada", async (check) => {
  check.aoSair(() => p.unroute("**/api/calls"));
  await p.route("**/api/calls", (r) => r.fulfill({ json: { supported: true, current: null, devices: [], device: null } }));
  const descobriu = p.waitForResponse((r) => /\/api\/calls$/.test(r.url()));
  await p.evaluate(() => window.dispatchEvent(new CustomEvent("inbox:agent-sync")));
  await descobriu;
  await p.waitForTimeout(100);
  const base = { id: "C1", peer: "551199@s.whatsapp.net", chatJid: jid, name: "Mariana Souza", direction: "in", muted: false, startedAt: null, endReason: null };
  const chamada = (patch) => p.evaluate((c) => window.dispatchEvent(new CustomEvent("inbox:call", { detail: c })), { ...base, ...patch });
  const faixa = await nasce(p, ".call-bar");
  await chamada({ state: "ringing" });
  const f = await faixa();
  check(f?.[0]?.nome === "motion-drop-in" && usa(f[0], "fast") && soMovimento(f[0]), "a faixa desce com a ficha fast", f);
  await esperaFicha(p, "fast");
  await esperaAnims(p, ".call-bar");
  await p.evaluate(() => { window.__troca = window.__quando(() => { const a = window.__anims(".call-bar"); return a.length ? a : null; }); });
  await chamada({ state: "active", startedAt: Date.now() });
  const troca = (await p.evaluate(() => window.__troca)) ?? [];
  check(troca.some((x) => /call-bar__text/.test(x.el) && usa(x, "fast")) && troca.some((x) => /call-bar__actions/.test(x.el) && usa(x, "fast")), "atender: o conteúdo troca com a ficha fast", troca);
  check(!troca.some((x) => x.nome === "motion-drop-in"), "a faixa não entra de novo", troca);
  await esperaFicha(p, "fast");
  await p.evaluate(() => {
    window.__faixa = new Promise((done) => {
      let saiu = null;
      const observer = new MutationObserver(() => {
        const el = document.querySelector(".call-bar");
        if (el?.matches(".call-bar[data-closing]")) saiu ??= performance.now();
        if (!el) { observer.disconnect(); done(saiu === null ? null : Math.round(performance.now() - saiu)); }
      });
      observer.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ["data-closing"] });
    });
  });
  await p.evaluate(() => { window.__deixa = window.__quando(() => { const el = document.querySelector(".call-bar[data-closing]"); const a = el ? window.__anims(".call-bar") : []; return a.length ? { anims: a, inerte: el.inert } : null; }, 8000); });
  await chamada({ state: "ended", endReason: "hangup" });
  const deixa = (await p.evaluate(() => window.__deixa)) ?? { anims: [], inerte: false };
  const saindo = deixa.anims;
  check(saindo.some((x) => x.transicao && x.proprio !== false && usa(x, "exit")), "a saída da faixa usa a ficha exit", saindo);
  check(deixa.inerte, "a faixa que sai não recebe clique");
  const dur = await p.evaluate(() => window.__faixa);
  noPrazo(check, dur !== null && saiuNaFicha(dur), "o fim da saída coincide com a remoção da faixa", dur);
}, { principal: true, info: true });

// ---------- prints do meio do movimento (PRINTS=1) ----------
if (p && process.env.PRINTS) {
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
  // Quem sai é tirado da tela por um temporizador do tempo da ficha exit: segura esses temporizadores enquanto o print é tirado.
  const holdTimers = () => p.evaluate((exit) => { const st = window.setTimeout; window.__st = st; window.setTimeout = (fn, ms, ...a) => st(fn, ms === exit ? 2500 : ms, ...a); }, MOTION.exit.duration);
  const freeTimers = () => p.evaluate(() => { window.setTimeout = window.__st; });
  await swallowToast(p);
  await esperaFicha(p, "exit");

  await receive(p, jid, "Combinado, o motorista já está a caminho.");
  await freeze("receber", 50, 0);
  await esperaFicha(p, "bubble");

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
  await esperaFicha(p, "move");

  await p.getByLabel("Abrir configurações").click();
  await p.waitForSelector(".drawer__panel--settings");
  await freeze("configuracoes-abrindo", 90);
  await esperaFicha(p, "panel");
  await holdTimers();
  await p.keyboard.press("Escape");
  await freeze("configuracoes-saindo", 90);
  await freeTimers();
  await p.waitForTimeout(2800);

  await openWithMedia(p, "Carlos");
  await esperaFicha(p, "fast");
  // A miniatura carrega sob demanda: longe do fim da conversa ela fica sem tamanho até entrar na tela.
  await p.locator('img[data-media-id="IMG-PAISAGEM"]').evaluate((el) => (el.closest("button") ?? el).scrollIntoView({ block: "center", behavior: "instant" }));
  await p.waitForFunction(() => document.querySelector('img[data-media-id="IMG-PAISAGEM"]')?.naturalWidth > 0);
  await p.locator('img[data-media-id="IMG-PAISAGEM"]').click();
  await p.waitForSelector(".viewer-shell .zoomable img");
  await freeze("imagem-abrindo", 110, 70);
  await esperaFicha(p, "move");
  await p.screenshot({ path: `${out}/prints/imagem-aberta.png` });
  await p.keyboard.press("Escape");
  await esperaFicha(p, "exit");
}

const errors = [];
if (p) {
  errors.push(...p.errors);
  await close(p);
}

// ---------- "Reduzir animações": nada pode rodar ----------
/** Sai sem `data-closing` nem animação (vale sempre) e em até 100 ms (só relatado com LENTO). */
const naHora = (check, nome, out) => {
  check(out.gone !== null && out.anims === 0 && !out.closing, nome, out);
  noPrazo(check, out.gone !== null && out.gone <= 100, `${nome} (até 100 ms)`, out.gone);
};
for (const how of comReduzido ? ["sistema", "app"] : []) {
  p = await open(how === "sistema" ? "reduzido" : "reduzido-app", { reduced: how === "sistema", appReduced: how === "app" });
  p.reduced = true;
  if (how === "app") await p.evaluate(() => { document.documentElement.dataset.motion = "reduced"; });
  jid = await openChat(p, "Mariana");
  await esperaFicha(p, "bubble");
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
    check((await p.locator(`.chat-row[data-drop-jid="${target.jid}"] .count`).textContent()) === "1", "o contador da lista mostra o número na hora");
    // Abas: o destaque troca na hora.
    const troca = await reposiciona(p, LISTA, () => p.locator(".list-pane__status-tabs [role=tab]").nth(3).click());
    check(troca.ok, "lista: o destaque troca na hora", troca.r);
    await p.locator(".list-pane__status-tabs [role=tab]").nth(0).click();
    await watch();
    check(seen.length === 0, "nenhuma animação roda (mensagem, lista, botão de enviar e reação)", seen.slice(0, 5));
    check(await atBottom(p), "a conversa termina rolada no fim");
    // Rolada para cima: o contador troca o número na hora.
    await presence(p, jid, "composing");
    await p.locator(".messages").evaluate((el) => { el.scrollTop = el.scrollHeight - el.clientHeight - 1200; });
    await p.waitForSelector(".jump-end");
    for (const n of ["1", "2"]) {
      await p.evaluate((n) => { window.__cont = window.__quando(() => { const c = document.querySelector(".jump-end .count"); return c?.textContent.includes(n) ? { texto: c.textContent, anims: window.__anims(".jump-end .count") } : null; }); }, n);
      await receive(p, jid, `Nova ${n} com animações reduzidas.`);
      const cont = await p.evaluate(() => window.__cont);
      check(cont?.texto === n && cont.anims.length === 0, `contador mostra ${n} na hora`, cont);
    }
    await watch();
    check(seen.length === 0, "nenhuma animação no status nem no contador", seen.slice(0, 5));
    // Visualizador: abre e fecha sem animação nenhuma, e fecha na hora.
    await openWithMedia(p, "Carlos");
    await p.locator('img[data-media-id="IMG-PAISAGEM"]').click();
    await p.waitForSelector(".viewer-shell");
    const viewer = [];
    for (let i = 0; i < 5; i++) { viewer.push(...(await anims(p))); await p.waitForTimeout(40); }
    await p.keyboard.press("Escape");
    const goneAt = await p.evaluate(() => new Promise((done) => { const t0 = performance.now(); const f = () => (document.querySelector(".viewer-shell") ? (performance.now() - t0 > 1000 ? done(null) : requestAnimationFrame(f)) : done(performance.now() - t0)); f(); }));
    check(viewer.length === 0, "visualizador: nenhuma animação ao abrir", viewer.slice(0, 5));
    check(goneAt !== null, "visualizador: sai do DOM", goneAt);
    noPrazo(check, goneAt !== null && goneAt <= 50, "visualizador: fecha na hora", goneAt);
    // Configurações, um menu e um modal: abrem e fecham sem animação e saem na hora.
    await p.getByLabel("Abrir configurações").click();
    await p.waitForSelector(".drawer__panel--settings");
    const settings = [];
    for (let i = 0; i < 4; i++) { settings.push(...(await anims(p, ".drawer"))); await p.waitForTimeout(40); }
    await p.getByRole("tab", { name: "Aparência" }).click();
    for (let i = 0; i < 3; i++) { settings.push(...(await anims(p, ".drawer"))); await p.waitForTimeout(40); }
    check(parado(await retangulos(p, CONFIG)), "configurações: o destaque troca na hora", await retangulos(p, CONFIG));
    await watchExit(p, ".drawer");
    await p.keyboard.press("Escape");
    const sOut = await exitResult(p);
    check(settings.length === 0, "configurações: nenhuma animação ao abrir nem ao trocar de aba", settings.slice(0, 5));
    naHora(check, "configurações: saem na hora, sem animação", sOut);
    await p.locator(".chat-item").nth(2).click({ button: "right" });
    await p.waitForSelector(".ctx-menu--chat");
    await watchExit(p, ".ctx-menu--chat");
    await p.keyboard.press("Escape");
    const mOut = await exitResult(p);
    naHora(check, "menu: sai na hora, sem animação", mOut);
    await p.getByLabel("Mensagens favoritas").click();
    await p.waitForSelector(".modal");
    await watchExit(p, ".modal");
    await p.keyboard.press("Escape");
    const dOut = await exitResult(p);
    naHora(check, "modal: sai na hora, sem animação", dOut);
  }, { principal: true });
  await scene(p, `12 menus com animações reduzidas (${how})`, async (check) => {
    jid = await openChat(p, "Mariana");
    await p.locator(".messages").evaluate((el) => { el.scrollTop = el.scrollHeight; });
    await p.waitForTimeout(100);
    // Abre, olha na hora (nada animando, itens já visíveis) e fecha na hora.
    const confere = async (nome, sel, abrir, fechar = () => p.keyboard.press("Escape")) => {
      await abrir();
      await p.waitForSelector(sel);
      await esperaCurtas(p, sel);
      const r = await p.evaluate((s) => { const el = document.querySelector(s); return { anims: window.__anims(s).length, invisiveis: [el, ...el.children].filter((x) => getComputedStyle(x).opacity === "0").length }; }, sel);
      check(r.anims === 0 && r.invisiveis === 0, `${nome}: abre na hora, sem animação nem item esperando`, r);
      await watchExit(p, sel);
      await fechar();
      const out = await exitResult(p);
      naHora(check, `${nome}: fecha na hora`, out);
    };
    const ultima = () => p.locator(".message-row").last();
    await confere("menu da mensagem", MENU, () => ultima().locator(".bubble").click({ button: "right" }));
    await confere("menu da conversa", CONVERSA, () => p.locator(".chat-item").nth(2).click({ button: "right" }));
    await confere("seletor de reação", ".reaction-picker", async () => { await ultima().hover(); await ultima().getByRole("button", { name: "Reagir", exact: true }).click(); });
    await confere("seletor de emoji", ".composer .emoji-picker", () => p.locator('.composer button[aria-label="Emojis"]').click());
    await confere("respostas rápidas", "#quick-menu", async () => { await p.locator(".composer textarea").fill("/"); }, () => p.locator(".composer textarea").fill(""));
  }, { principal: true });
  await scene(p, `13 painéis com animações reduzidas (${how})`, async (check) => {
    for (const [abre, sel, fecha] of [
      ['[aria-label="Abrir configurações"]', ".drawer__panel--settings", null],
      [".chat-pane__notes-toggle", ".notes", '[aria-label="Fechar notas e lembretes"]'],
      [".chat-pane__who", ".profile", '[aria-label="Fechar perfil"]'],
      ['button[aria-label="Nova conversa"]', ".contacts-panel", null],
      ['[aria-label="Mensagens favoritas"]', ".modal__panel", null],
    ]) {
      await p.locator(abre).click();
      await p.waitForSelector(sel);
      // O Perfil busca os dados depois de abrir: os blocos que chegam têm a animação de .01ms, que leva um quadro.
      await p.waitForTimeout(150);
      const r = await p.evaluate((s) => { const el = document.querySelector(s); const blocos = [el, ...el.querySelectorAll(":scope > *, .settings-layout > *, .notes__body > *")]; return { anims: window.__anims(s).length, invisiveis: blocos.filter((x) => getComputedStyle(x).opacity === "0" && getComputedStyle(x).display !== "none").map((x) => x.className), deslocados: blocos.filter((x) => !/resize/.test(String(x.className)) && getComputedStyle(x).transform !== "none").map((x) => x.className) }; }, sel);
      check(r.anims === 0 && r.invisiveis.length === 0 && r.deslocados.length === 0, `${sel}: abre na hora, sem animação nem bloco esperando`, r);
      await watchExit(p, sel);
      if (fecha) await p.locator(fecha).click();
      else await p.keyboard.press("Escape");
      const out = await exitResult(p);
      naHora(check, `${sel}: fecha na hora`, out);
    }
  }, { principal: true });
  await scene(p, `15 campo com animações reduzidas (${how})`, async (check) => {
    await irPara(p, "Mariana");
    await p.waitForTimeout(150);
    const aparece = async (nome, sel) => {
      await p.waitForSelector(sel);
      await esperaCurtas(p, sel);
      const r = await p.evaluate((s) => ({ anims: window.__anims(s).length, invisiveis: [...document.querySelectorAll(`${s}, ${s} > *`)].filter((x) => getComputedStyle(x).opacity === "0").length }), sel);
      check(r.anims === 0 && r.invisiveis === 0, `${nome}: aparece na hora`, r);
    };
    const some = async (nome, sel, como) => {
      await watchExit(p, sel);
      await como();
      const out = await exitResult(p);
      naHora(check, `${nome}: sai na hora`, out);
      check((await semSobras(p)) === 0, `${nome}: nada preso com data-closing ou inert`, await semSobras(p));
    };
    await anexar(p, 2);
    await aparece("bandeja", ".attachments");
    const tirar = () => p.locator(".attachment button[aria-label^=Remover]").first().click();
    await p.evaluate(() => { window.__tirou = window.__quando(() => (document.querySelectorAll(".attachment:not([data-closing])").length === 1 ? { total: document.querySelectorAll(".attachment").length, sobras: document.querySelectorAll(".chat-pane [data-closing], .chat-pane [inert]").length } : null)); });
    await tirar();
    const tirou = await p.evaluate(() => window.__tirou);
    check(tirou?.total === 1 && tirou.sobras === 0, "anexo tirado some na hora", tirou);
    await some("último anexo", ".attachments", tirar);
    await responder(p);
    await aparece("barra de resposta", ".reply-bar");
    await some("barra de resposta", ".reply-bar", () => p.getByRole("button", { name: "Cancelar resposta" }).click());
    await selecionar(p);
    await aparece("barra de seleção", ".selection-bar");
    await some("barra de seleção", ".selection-bar", () => p.getByRole("button", { name: "Cancelar seleção" }).click());
    await gravar(p);
    await aparece("barra de gravação", ".recording");
    await some("barra de gravação", ".recording", () => p.getByRole("button", { name: "Descartar gravação (Esc)" }).click());
  }, { principal: true });
  await scene(p, `14 avisos com animações reduzidas (${how})`, async (check) => {
    await permiteCopiar(p);
    await irPara(p, "Mariana");
    await limpaAvisos(p);
    // Prazo parado: os avisos de 4 s não somem enquanto a máquina lenta confere.
    await relogio(p);
    check.aoSair(async () => {
      await limpaAvisos(p);
      await p.evaluate(() => window.__relogioReal());
    });
    const seen = [];
    for (let i = 0; i < 3; i++) { await copiar(p); seen.push(...(await anims(p, ".toasts"))); }
    await forA(p);
    await p.waitForFunction(() => document.querySelectorAll(".toast:not([data-closing])").length === 3);
    await esperaCurtas(p, ".toasts");
    const a = await pilha(p);
    check(a.length === 3 && emPilha(a), "a pilha continua pilha, no lugar na hora", a);
    const frente = await p.locator(".toast").first().boundingBox();
    await p.mouse.move(frente.x + 60, frente.y + frente.height / 2);
    await p.waitForTimeout(300); // no Vidro, sem placa de vídeo, o quadro da transição de .01 ms demora
    seen.push(...(await anims(p, ".toasts")));
    check(emLista(await pilha(p)), "abre na hora", await pilha(p));
    await p.evaluate(() => { window.__fechou = window.__quando(() => (document.querySelectorAll(".toast:not([data-closing])").length === 2 ? { total: document.querySelectorAll(".toast").length, anims: window.__anims(".toasts") } : null)); });
    await p.getByLabel("Fechar aviso").first().click();
    const fechou = await p.evaluate(() => window.__fechou);
    seen.push(...(fechou?.anims ?? []), ...(await anims(p, ".toasts")));
    check(fechou?.total === 2, "fechar tira na hora", fechou);
    check(seen.length === 0, "nenhuma animação nos avisos", seen.slice(0, 5));
    await forA(p);
    await limpaAvisos(p);
  }, { principal: true });
  errors.push(...p.errors);
  await close(p);
}

if (!results.length) { failed++; results.push({ cena: "passada", erro: "nenhuma cena rodou", conferencias: [] }); console.log("FALHOU: nenhuma cena rodou."); }
results.push({ cena: "console", conferencias: [{ ok: errors.length === 0, text: "sem erros no console", extra: errors }] });
if (errors.length) { failed++; console.log(`FALHOU console · ${errors.join(" | ")}`); }
await restoreStyle();
writeFileSync(`${out}/animacoes.json`, JSON.stringify(results.map((r) => ({ estilo: uiStyle, ...r })), null, 2));
const lines = results.map((r) => {
  const bad = (r.conferencias ?? []).filter((c) => !c.ok).map((c) => c.text);
  return `| ${r.cena} | ${r.erro || bad.length ? `FALHOU: ${[r.erro, ...bad].filter(Boolean).join("; ").replaceAll("|", "/")}` : "ok"} | ${r.quadros ? `${r.quadros.max} ms` : ""} | ${r.quadros ? `${r.quadros.p95} ms` : ""} |`;
});
writeFileSync(`${out}/resumo.md`, [`### Animações · ${passName}: ${failed ? `${failed} conferência(s) falharam` : "tudo certo"}`, "", `Quadros ${framesStrict ? `com limite (máx ${FRAME_MAX} ms, p95 ${FRAME_P95} ms)` : "só relatados"}${process.env.SEM_VIDEO ? ", sem gravar vídeo" : ", gravando vídeo"}.`, "", "| Cena | Resultado | Quadro mais longo | p95 |", "|---|---|---|---|", ...lines, ""].join("\n"));
await browser.close();
console.log(`${passName}: ${failed ? `${failed} conferência(s) falharam${measureOnly ? " (só medindo)" : ""}.` : "Tudo certo."}`);
process.exit(failed && !measureOnly ? 1 : 0);
