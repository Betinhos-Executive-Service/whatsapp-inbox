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
// Gera <saída>/animacoes.webm, <saída>/reduzido.webm, <saída>/reduzido-app.webm e <saída>/animacoes.json.
import { createRequire } from "node:module";
import { mkdirSync, writeFileSync } from "node:fs";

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

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });
const results = [];
let failed = 0;

function initScript() {
  // "Conectado" só na tela, e os ouvintes do SSE guardados para simular eventos do servidor.
  const fix = (o) => { const c = o.connection ?? o; c.status = "conectado"; return o; };
  const add = EventSource.prototype.addEventListener;
  window.__sse = {};
  EventSource.prototype.addEventListener = function (t, fn, ...r) {
    window.__sse[t] = (data) => fn({ data: JSON.stringify(data) });
    if (t === "state") return add.call(this, t, (e) => fn({ data: JSON.stringify(fix(JSON.parse(e.data))) }), ...r);
    if (t === "connection") return add.call(this, t, (e) => fn({ data: JSON.stringify(fix({ connection: JSON.parse(e.data) }).connection) }), ...r);
    return add.call(this, t, fn, ...r);
  };
  // Tempo entre quadros enquanto a cena roda.
  const frames = { on: false, last: 0, list: [] };
  const tick = (t) => {
    if (frames.on) { if (frames.last) frames.list.push(t - frames.last); frames.last = t; }
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
  window.__framesStart = () => { frames.on = true; frames.last = 0; frames.list = []; };
  window.__framesStop = () => { frames.on = false; return frames.list; };
  // Animações em curso, fora as que giram sem fim (spinner) e as zeradas por "Reduzir animações".
  window.__anims = (selector) => document.getAnimations().flatMap((a) => {
    const timing = a.effect?.getTiming?.() ?? {};
    const el = a.effect?.target;
    if (!el || timing.iterations === Infinity || !(Number(timing.duration) > 1) || a.playState !== "running") return [];
    if (selector && !el.closest(selector)) return [];
    const props = [...new Set((a.effect.getKeyframes?.() ?? []).flatMap((k) => Object.keys(k)))].filter((k) => !["offset", "easing", "composite", "computedOffset"].includes(k));
    return [{ el: `${el.tagName.toLowerCase()}.${String(el.className).split(" ")[0]}`, nome: a.animationName ?? a.transitionProperty ?? "script", props, ms: Number(timing.duration) }];
  });
}

async function open(name, { reduced = false } = {}) {
  const ctx = await browser.newContext({
    viewport: { width: 1280, height: 800 }, locale: "pt-BR", colorScheme: "light",
    reducedMotion: reduced ? "reduce" : "no-preference",
    ...(process.env.SEM_VIDEO ? {} : { recordVideo: { dir: out, size: { width: 1280, height: 800 } } }),
  });
  const p = await ctx.newPage();
  p.errors = [];
  p.on("console", (m) => { if (m.type() === "error" && !/api\/photo\//.test(m.location().url ?? "") && !/404/.test(m.text())) p.errors.push(m.text().slice(0, 200)); });
  p.on("pageerror", (e) => p.errors.push(String(e).slice(0, 200)));
  await p.addInitScript(initScript);
  await p.route("**/api/state", async (r) => { const res = await r.fetch(); const j = await res.json(); j.connection.status = "conectado"; await r.fulfill({ response: res, json: j }); });
  // Mensagens "enviadas" nesta sessão: o servidor não as tem, então entram na releitura do fim da conversa.
  p.sent = [];
  await p.route(/\/api\/chats\/[^/]+\/messages$/, async (r) => {
    if (r.request().method() !== "GET") return r.fallback();
    const res = await r.fetch();
    const list = await res.json();
    const jid = decodeURIComponent(r.request().url().match(/chats\/([^/]+)\/messages/)[1]);
    await r.fulfill({ response: res, json: [...list, ...p.sent.filter((m) => m.chatJid === jid)] });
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
  const frames = (await p.evaluate(() => window.__framesStop())).sort((a, b) => a - b);
  const stat = { n: frames.length, max: Math.round(frames.at(-1) ?? 0), p95: Math.round(frames[Math.floor(frames.length * 0.95)] ?? 0) };
  if (!p.reduced && !info) {
    check(stat.max <= FRAME_MAX, `nenhum quadro acima de ${FRAME_MAX} ms`, stat.max);
    check(stat.p95 <= FRAME_P95, `95% dos quadros em até ${FRAME_P95} ms`, stat.p95);
  }
  results.push({ cena: name, quadros: stat, ...(error ? { erro: error } : {}), conferencias: checks });
  const bad = checks.filter((c) => !c.ok);
  console.log(`${error || bad.length ? "FALHOU" : "ok    "} ${name} · quadros ${stat.n}, máx ${stat.max} ms, p95 ${stat.p95} ms${error ? ` · ${error}` : ""}${bad.length ? ` · ${bad.map((c) => `${c.text}${c.extra === undefined ? "" : ` (${JSON.stringify(c.extra)})`}`).join("; ")}` : ""}`);
}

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

const errors = [...p.errors];
await close(p);

// ---------- "Reduzir animações": nada pode rodar ----------
for (const how of ["sistema", "app"]) {
  p = await open(how === "sistema" ? "reduzido" : "reduzido-app", { reduced: how === "sistema" });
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
    check(seen.length === 0, "nenhuma animação roda", seen.slice(0, 5));
    check(await atBottom(p), "a conversa termina rolada no fim");
  });
  errors.push(...p.errors);
  await close(p);
}

results.push({ cena: "console", conferencias: [{ ok: errors.length === 0, text: "sem erros no console", extra: errors }] });
if (errors.length) { failed++; console.log(`FALHOU console · ${errors.join(" | ")}`); }
writeFileSync(`${out}/animacoes.json`, JSON.stringify(results, null, 2));
await browser.close();
console.log(failed ? `${failed} conferência(s) falharam${measureOnly ? " (só medindo)" : ""}.` : "Tudo certo.");
process.exit(failed && !measureOnly ? 1 : 0);
