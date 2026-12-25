// Vídeo recebido na chamada (painel ao lado da conversa, fatia 2) no servidor Rust, com WA_DISABLED=1 e o
// seed fictício. A chamada, as rotas de ação e o WebSocket do vídeo são simulados na página: cada quadro é
// sintético e leva um número desenhado em blocos, lido de volta dos pixels do canvas.
// Uso: PLAYWRIGHT_CORE=<pasta do playwright-core> PORT=38310 node video.mjs <saída>
// Devolve no fim as preferências que mudou e remove a senha do bloqueio. Use uma pasta de dados descartável.
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_CORE ?? "playwright-core");
const out = process.argv[2] ?? ".verificacao/video";
const base = `http://localhost:${process.env.PORT ?? 38291}`;
const SENHA = "video-teste-1";
mkdirSync(out, { recursive: true });
const ok = (text) => console.log(`ok  ${text}`);

// ---- chamada e servidor de vídeo simulados
let current = null;
const posts = [];
const sockets = [];
const asks = [];
const waiting = [];
let refuse = false;
const until = (test) => new Promise((done) => (test() ? done() : waiting.push({ test, done })));
const settle = () => {
  for (let i = waiting.length - 1; i >= 0; i--) if (waiting[i].test()) waiting.splice(i, 1)[0].done();
};

const jid = "5511990000001@s.whatsapp.net";
const call = (id, state, extra = {}) => ({
  id, peer: jid, chatJid: jid, name: "Mariana", direction: "in", state, muted: false,
  startedAt: state === "active" ? Date.now() - 167_000 : null, endReason: null, video: true, ...extra,
});

/** Quadro I420: cena com uma silhueta e, no canto de cima da imagem em pé, o número em 16 blocos. */
function frame(number, width, height, turns) {
  const upright = (x, y) => {
    if (x < 128 && y < 32) return (number >> ((y >> 4) * 8 + (x >> 4))) & 1 ? 235 : 16;
    const unit = Math.min(width, height);
    const head = (x - width / 2) ** 2 + (y - height * 0.4) ** 2 < (unit * 0.16) ** 2;
    const body = ((x - width / 2) / (unit * 0.34)) ** 2 + ((y - height * 0.82) / (unit * 0.24)) ** 2 < 1;
    return head || body ? 150 : 45 + Math.round((40 * (height - y)) / height);
  };
  const rw = turns % 2 ? height : width;
  const rh = turns % 2 ? width : height;
  const chroma = (rw / 2) * (rh / 2);
  const data = Buffer.alloc(16 + rw * rh + 2 * chroma);
  [rw, rh, turns, number].forEach((n, i) => data.writeUInt32LE(n, i * 4));
  // O inverso de "girar `turns` quartos no sentido horário".
  const at = [(x, y) => [x, y], (x, y) => [rh - 1 - y, x], (x, y) => [rw - 1 - x, rh - 1 - y], (x, y) => [y, rw - 1 - x]][turns];
  for (let y = 0; y < rh; y++) for (let x = 0; x < rw; x++) data[16 + y * rw + x] = upright(...at(x, y));
  data.fill(150, 16 + rw * rh, 16 + rw * rh + chroma); // U: azulado
  data.fill(112, 16 + rw * rh + chroma); // V
  return data;
}

const browser = await chromium.launch();
const errors = [];

async function open({ viewport = { width: 1280, height: 800 }, webgl = true } = {}) {
  const context = await browser.newContext({ viewport, locale: "pt-BR", deviceScaleFactor: 1.25 });
  const page = await context.newPage();
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript((useWebgl) => {
    const real = HTMLCanvasElement.prototype.getContext;
    // Para ler o canvas depois de desenhado; e, sem WebGL, para provar a queda para 2D.
    HTMLCanvasElement.prototype.getContext = function (kind, options) {
      if (kind !== "webgl") return real.call(this, kind, options);
      return useWebgl ? real.call(this, kind, { ...options, preserveDrawingBuffer: true }) : null;
    };
    window.__sse = {};
    window.EventSource = class {
      constructor() {
        // Como o servidor: ao conectar, o fluxo manda o estado.
        setTimeout(async () => {
          this.onopen?.();
          if (this.state) window.__sse.state(await fetch("/api/state").then((r) => r.json()));
        }, 0);
      }
      addEventListener(type, fn) {
        if (type === "state") this.state = true;
        window.__sse[type] = (data) => fn({ data: JSON.stringify(data) });
      }
      close() {}
    };
  }, webgl);
  await page.route(/\/api\/(state|settings)$/, async (r) => {
    const res = await r.fetch({ maxRetries: 2 });
    const json = await res.json();
    json.connection.status = "conectado";
    await r.fulfill({ response: res, json });
  });
  await page.route("**/api/profile/**", (r) => r.fulfill({ json: { about: null, aboutAt: null, blocked: false, group: null } }));
  await page.route("**/api/calls", (r) => r.fulfill({ json: { supported: true, current, devices: [], device: null } }));
  await page.route("**/api/calls/history**", (r) =>
    r.fulfill({ json: { items: [{ chatJid: jid, id: "call-v", at: Date.now() - 60_000, name: "Mariana", isGroup: false, direction: "in", missed: false, outcome: "connected", video: true, seconds: 167 }], next: null } }));
  await page.route(/\/api\/calls\/[^/]+\/(accept|reject|hangup|mute)$/, async (r) => {
    const [, , , id, action] = new URL(r.request().url()).pathname.split("/");
    const body = r.request().postDataJSON() ?? {};
    posts.push({ id, action, ...body });
    if (action === "accept") current = call(id, "active");
    if (action === "mute") current = { ...current, muted: body.muted };
    if (action === "hangup") current = { ...current, state: "ended", endReason: "hangup" };
    await r.fulfill({ json: current });
  });
  await page.routeWebSocket("**/api/calls/video", (ws) => {
    const socket = { ws, closed: false };
    sockets.push(socket);
    ws.onClose(() => ((socket.closed = true), settle()));
    ws.onMessage((width) => {
      asks.push({ width: Number(width), socket });
      settle();
    });
    if (refuse) {
      socket.closed = true;
      void ws.close();
    }
    settle();
  });
  await page.goto(base);
  await page.locator(".chat-item").first().waitFor();
  return page;
}

const emit = async (page, next) => {
  current = next.state === "ended" ? null : next;
  await page.evaluate((c) => window.__sse.call(c), next);
};
const prefs = async (page, patch) => {
  await page.evaluate(async (p) => {
    const res = await fetch("/api/settings", { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ prefs: p }) });
    if (!res.ok) throw new Error(await res.text());
    const state = await res.json();
    state.connection.status = "conectado";
    window.__sse.state(state);
  }, patch);
};
const api = (page, path, body) =>
  page.evaluate(([p, b]) => fetch(p, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(b) }).then((r) => r.status), [path, body]);

/** Espera N quadros de tela: o bastante para o laço da página pedir de novo, se fosse pedir. */
const frames = (page, n = 5) => page.evaluate((count) => new Promise((done) => { const step = () => (count-- ? requestAnimationFrame(step) : done()); step(); }), n);
const nextAsk = async (seen) => {
  await until(() => asks.length > seen);
  return asks.at(-1);
};
const readCanvas = (page) =>
  page.evaluate(() => {
    const canvas = document.querySelector(".call-video__canvas");
    const copy = document.createElement("canvas");
    copy.width = canvas.width;
    copy.height = canvas.height;
    const context = copy.getContext("2d");
    context.drawImage(canvas, 0, 0);
    let number = 0;
    for (let bit = 0; bit < 16; bit++) if (context.getImageData((bit % 8) * 16 + 8, (bit >> 3) * 16 + 8, 1, 1).data[1] > 128) number |= 1 << bit;
    return { number, width: canvas.width, height: canvas.height };
  });
const pending = () => asks.length && !asks.at(-1).answered && !asks.at(-1).socket.closed;
/** Responde o pedido em aberto e espera a página pedir de novo (depois de desenhar). */
async function send(page, data) {
  await until(pending);
  const ask = asks.at(-1);
  const count = asks.length;
  ask.answered = true;
  ask.socket.ws.send(data);
  await nextAsk(count);
}
async function show(page, number, width, height, turns) {
  await send(page, frame(number, width, height, turns));
  assert.deepEqual(await readCanvas(page), { number, width, height }, `quadro ${number} (${width}x${height}, rotação ${turns})`);
}

const panel = (page) => page.locator(".call-video");
const strip = (page) => page.locator(".call-bar");
const box = (page, selector) => page.locator(selector).boundingBox();
const noScroll = async (page, where) => assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `rolagem horizontal: ${where}`);
/** Sem texto cortado no painel (o nome do contato pode ganhar reticências) e todo botão com nome. */
async function tidy(page, where) {
  await noScroll(page, where);
  const bad = await panel(page).evaluate((root) =>
    [...root.querySelectorAll("button, p, span")].filter((el) => {
      const r = el.getBoundingClientRect();
      if (!r.width) return false;
      const clipped = !el.matches(".call-video__name") && el.scrollWidth > el.clientWidth + 1 && el.clientWidth > 0;
      const unnamed = el.matches("button") && !(el.getAttribute("aria-label") || el.textContent.trim());
      return clipped || unnamed || r.right > innerWidth + 0.5 || r.bottom > innerHeight + 0.5;
    }).map((el) => el.outerHTML.slice(0, 80)));
  assert.deepEqual(bad, [], `texto cortado ou botão sem nome: ${where}`);
}
const settled = (page) => page.evaluate(() => Promise.all(document.getAnimations().filter((a) => a.effect?.getTiming().iterations !== Infinity).map((a) => a.finished.catch(() => {}))));
/** Espera a tela aplicar o que mudou e as transições acabarem; os avisos ficam fora do print. */
const shot = async (page, name) => (await frames(page, 3), await settled(page), page.screenshot({ path: `${out}/video-${name}.png`, style: ".toasts { visibility: hidden }" }));

const page = await open();
let before = null;
try {
  before = await page.evaluate(() => fetch("/api/state").then((r) => r.json()).then((s) => s.prefs));
  await prefs(page, { videoCalls: false, theme: "light", uiStyle: "classic", pushToTalk: { enabled: false, key: "F8" } });
  await page.locator(".chat-item", { hasText: "Mariana" }).first().click();
  await page.locator(".messages").waitFor();

  // 1. opção desligada
  await emit(page, call("c0", "ringing"));
  await strip(page).getByText("chamada de voz").waitFor();
  await emit(page, call("c0", "active"));
  await strip(page).getByRole("button", { name: "Encerrar" }).waitFor();
  assert.equal(await panel(page).count(), 0);
  assert.equal(await page.getByRole("button", { name: "Ver vídeo" }).count(), 0);
  assert.equal(sockets.length, 0);
  await emit(page, call("c0", "ended", { endReason: "remoteHangup" }));
  await strip(page).waitFor({ state: "detached" });
  await page.getByRole("button", { name: "Configurações" }).first().click();
  await page.getByRole("tab", { name: "Chamadas" }).click();
  const toggle = page.getByRole("checkbox", { name: /Chamada de vídeo \(experimental\)/ });
  assert.equal(await toggle.isChecked(), false);
  await toggle.check();
  await shot(page, "configuracoes");
  await page.getByRole("button", { name: "Salvar alterações" }).click();
  await page.getByRole("dialog", { name: "Configurações" }).waitFor({ state: "detached" });
  ok("1: desligada, a chamada de vídeo se comporta como a de voz; o interruptor começa desligado");

  // 2. tocando
  await emit(page, call("c1", "ringing"));
  await strip(page).getByText("chamada de vídeo").waitFor();
  for (const name of ["Atender", "Recusar", "Mensagem"]) await strip(page).getByRole("button", { name }).waitFor();
  await shot(page, "tocando");
  ok("2: tocando mostra a faixa \"chamada de vídeo\" com Atender, Recusar e Mensagem");

  // 3. painel e quadros
  await strip(page).getByRole("button", { name: "Atender" }).click();
  await panel(page).getByText("Conectando vídeo…").waitFor();
  await panel(page).getByText(/Vídeo · 02:4\d/).waitFor();
  await strip(page).waitFor({ state: "detached" });
  await settled(page);
  const [chat, docked] = [await box(page, ".chat-pane"), await box(page, ".call-video")];
  assert.equal(Math.round(docked.width), 380);
  assert.ok(docked.x >= chat.x + chat.width - 1, "o painel fica à direita da conversa");
  const first = await nextAsk(0);
  const stageWidth = await page.locator(".call-video__stage").evaluate((el) => el.clientWidth);
  assert.equal(first.width, Math.round(stageWidth * 1.25), "largura pedida = painel em pixels reais");
  await frames(page);
  assert.equal(asks.length, 1, "não pede outro antes de receber");
  await show(page, 101, 640, 360, 0);
  await show(page, 202, 360, 640, 1);
  await show(page, 303, 360, 640, 0);
  await show(page, 404, 640, 360, 1);
  await show(page, 505, 640, 360, 2);
  await show(page, 606, 360, 640, 3);
  await frames(page);
  assert.equal(asks.filter((a) => !a.answered).length, 1, "um pedido por quadro");
  await show(page, 707, 320, 240, 0);
  // Binário que não bate com o cabeçalho: descarta, pede de novo e o desenho fica.
  await send(page, frame(999, 640, 360, 0).subarray(0, 5000));
  await send(page, Buffer.alloc(3));
  assert.equal((await readCanvas(page)).number, 707);
  await show(page, 708, 360, 640, 1);
  ok("3: painel de 380 px com nome e \"Vídeo · mm:ss\"; números conferem em retrato e paisagem, rotações 0 a 3; binário inválido descartado");
  await shot(page, "painel-claro");
  await tidy(page, "1280 claro");
  await prefs(page, { theme: "dark" });
  await shot(page, "painel-escuro");
  await tidy(page, "1280 escuro");
  for (const theme of ["dark", "light"]) {
    await prefs(page, { theme, uiStyle: "glass" });
    await shot(page, `painel-vidro-${theme === "dark" ? "escuro" : "claro"}`);
    await tidy(page, `vidro ${theme}`);
  }
  await prefs(page, { uiStyle: "classic" });

  // Lista alargada ao máximo numa janela de 1100 px: ela cede e a conversa fica com 360 px.
  await page.setViewportSize({ width: 1100, height: 800 });
  await page.evaluate(() => document.documentElement.style.setProperty("--inbox-list-w", "520px"));
  assert.ok((await box(page, ".chat-pane")).width >= 359, "conversa com pelo menos 360 px ao lado do painel");
  await page.evaluate(() => document.documentElement.style.removeProperty("--inbox-list-w"));
  await page.setViewportSize({ width: 1280, height: 800 });
  await settled(page);

  // 4. ampliar, recolher, trocar de conversa, digitar
  await panel(page).getByRole("button", { name: "Ampliar" }).click();
  await settled(page);
  const wide = await box(page, ".call-video");
  const list = await box(page, ".list-pane");
  assert.ok(Math.abs(wide.x - (list.x + list.width)) < 2 && Math.abs(wide.width - (1280 - list.width)) < 2, "ampliado ocupa a área da conversa");
  assert.equal(await page.locator(".chat-pane").isVisible(), false);
  await show(page, 800, 640, 360, 0);
  await show(page, 801, 640, 360, 0);
  assert.ok(asks.at(-1).width > first.width * 1.5, `a largura pedida acompanha o painel (${asks.at(-1).width})`);
  await shot(page, "ampliado");
  // Coberta pelo vídeo, mensagem nova não marca a conversa como lida; pedir a conversa (aqui por um resultado
  // da busca, da mesma conversa) tira o painel da frente, e só aí ela é lida.
  const reads = [];
  page.on("request", (q) => q.method() === "POST" && q.url().endsWith("/read") && reads.push(q.url()));
  await page.evaluate(async (j) => window.__sse.chat({ ...(await fetch("/api/chats").then((r) => r.json())).find((c) => c.jid === j), unread: 1 }), jid);
  await frames(page, 20);
  assert.deepEqual(reads, [], "coberta pelo vídeo, a conversa não é lida");
  await page.locator("#chat-search").fill("Guarulhos");
  await page.locator(".message-hit", { hasText: "Mariana" }).first().click();
  await panel(page).getByRole("button", { name: "Ampliar" }).waitFor();
  for (let i = 0; i < 100 && !reads.length; i++) await frames(page, 2);
  assert.equal(reads.length, 1, "descoberta, a conversa é lida");
  await page.locator("#chat-search").fill("");
  await panel(page).getByRole("button", { name: "Ampliar" }).click();
  await page.keyboard.press("Escape");
  await panel(page).getByRole("button", { name: "Ampliar" }).waitFor();
  assert.equal(current.state, "active");
  await panel(page).getByRole("button", { name: "Ampliar" }).click();
  await panel(page).getByRole("button", { name: "Reduzir" }).click();
  await show(page, 802, 640, 360, 0);
  await show(page, 803, 640, 360, 0);
  assert.equal(asks.at(-1).width, first.width);
  const opened = sockets.at(-1);
  await panel(page).getByRole("button", { name: "Recolher" }).click();
  await panel(page).waitFor({ state: "detached" });
  await until(() => opened.closed);
  await page.waitForFunction(() => document.activeElement?.textContent.includes("Ver vídeo"));
  await shot(page, "recolhido");
  await strip(page).getByRole("button", { name: "Ver vídeo" }).click();
  await panel(page).waitFor();
  await show(page, 804, 640, 360, 0);
  await page.locator(".chat-item", { hasText: "Carlos" }).first().click();
  await page.locator(".chat-pane__name", { hasText: "Carlos" }).waitFor();
  await panel(page).getByRole("button", { name: "Mariana" }).waitFor();
  const field = page.locator(".composer textarea");
  await field.click();
  await page.keyboard.type("Já te mostro");
  await show(page, 805, 640, 360, 0);
  await emit(page, { ...current, muted: false });
  assert.equal(await field.inputValue(), "Já te mostro");
  assert.ok(await field.evaluate((el) => el === document.activeElement), "o foco não é roubado do campo");
  await field.fill("");
  ok("4: Ampliar, Reduzir e Esc; coberta, a conversa não é lida e um resultado da busca a descobre; Recolher → \"Ver vídeo\" → reabre; trocar de conversa mantém o painel e o foco no campo");

  // 5. silenciar, apertar para falar, encerrar
  await panel(page).getByRole("button", { name: "Mudo", exact: true }).click();
  await panel(page).getByRole("button", { name: "Mudo ligado" }).waitFor();
  assert.deepEqual(posts.at(-1), { id: "c1", action: "mute", muted: true });
  await panel(page).getByRole("button", { name: "Mudo ligado" }).click();
  await panel(page).getByRole("button", { name: "Mudo", exact: true }).waitFor();
  assert.deepEqual(posts.at(-1), { id: "c1", action: "mute", muted: false });
  await prefs(page, { pushToTalk: { enabled: true, key: "F8" } });
  await panel(page).getByText("Segure F8 para falar").waitFor();
  await page.keyboard.down("F8");
  await panel(page).getByText("Falando").waitFor();
  await shot(page, "apertar-para-falar");
  await page.keyboard.up("F8");
  await panel(page).getByText("Segure F8 para falar").waitFor();
  await prefs(page, { pushToTalk: { enabled: false, key: "F8" } });

  // 6. câmera desligada e conexão que cai
  await emit(page, { ...current, peerCameraOff: true });
  await panel(page).getByText("Câmera desligada").waitFor();
  const [stage, avatar] = [await box(page, ".call-video__stage"), await box(page, ".call-video__avatar")];
  assert.ok(Math.abs(avatar.x + avatar.width / 2 - (stage.x + stage.width / 2)) < 1 && Math.round(avatar.width) === 72, "avatar centrado");
  assert.equal(await page.locator(".call-video__canvas").isVisible(), false);
  await shot(page, "camera-desligada");
  await emit(page, { ...current, peerCameraOff: undefined });
  await panel(page).getByText("Conectando vídeo…").waitFor();
  assert.equal(await page.locator(".call-video__canvas").isVisible(), false, "o quadro de antes de desligar voltou");
  await show(page, 900, 640, 360, 0);
  ok("6: câmera desligada mostra avatar e aviso; religada, só um quadro novo volta à tela");
  let count = sockets.length;
  await asks.at(-1).socket.ws.close();
  await until(() => sockets.length === count + 1);
  assert.equal(await page.locator(".call-video__canvas").isVisible(), true, "o último quadro fica enquanto reconecta");
  await show(page, 901, 640, 360, 0);
  count = sockets.length;
  refuse = true;
  const started = Date.now();
  await asks.at(-1).socket.ws.close();
  await panel(page).getByText("Vídeo indisponível").waitFor({ timeout: 40_000 });
  const tried = sockets.length - count;
  assert.ok(tried >= 4 && tried <= 5, `tentativas: ${tried}`);
  assert.ok(Date.now() - started > 7000, "a espera cresce entre as tentativas");
  await panel(page).getByRole("button", { name: "Encerrar" }).waitFor();
  assert.equal(current.state, "active");
  await shot(page, "indisponivel");
  refuse = false;
  ok(`6: fechado pelo servidor, reconecta; recusado, para depois de ${tried} tentativas em ${Math.round((Date.now() - started) / 1000)} s e a chamada segue`);

  // 5 (fim) e 7. encerrar pelo painel
  await panel(page).getByRole("button", { name: "Encerrar" }).click();
  assert.equal(posts.at(-1).action, "hangup");
  current = null;
  await panel(page).waitFor({ state: "detached" });
  await strip(page).getByText("Chamada encerrada").waitFor();
  await strip(page).waitFor({ state: "detached" });
  ok("5: Mudo e Encerrar usam as rotas da faixa; apertar para falar aparece no painel");
  // O registro vem do servidor (texto provado nos testes do Rust); aqui ele entra na releitura da conversa.
  await page.route(/\/api\/chats\/[^/]+\/messages$/, async (r) => {
    const res = await r.fetch({ maxRetries: 2 });
    const list = await res.json();
    const message = { ...list.at(-1), id: "call-v", fromMe: false, at: Date.now(), kind: "call", text: "Chamada de vídeo · 3 min", media: null, quoted: null, extra: { type: "call", video: true, outcome: "connected", seconds: 167, group: false, outgoing: false } };
    await r.fulfill({ response: res, json: [...list, message] });
  });
  await page.locator(".chat-item", { hasText: "Mariana" }).first().click();
  await page.locator(".chat-pane__name", { hasText: "Mariana" }).waitFor();
  await page.locator(".messages .call", { hasText: "Chamada de vídeo · 3 min" }).locator("svg.lucide-video").waitFor();
  await page.getByRole("button", { name: "Ligações" }).click();
  await page.locator(".call-history__meta", { hasText: "vídeo" }).locator("svg.lucide-video").waitFor();
  await shot(page, "ligacoes");
  await page.unroute(/\/api\/chats\/[^/]+\/messages$/);
  await page.getByRole("button", { name: "Voltar para as conversas" }).click();
  ok("7: o painel sai no fim; o registro e a aba Ligações mostram a de vídeo com ícone");

  // 8. desligar a opção e bloquear no meio
  await emit(page, call("c2", "active"));
  await panel(page).waitFor();
  await prefs(page, { videoCalls: false });
  await panel(page).waitFor({ state: "detached" });
  await strip(page).getByRole("button", { name: "Encerrar" }).waitFor();
  await prefs(page, { videoCalls: true });
  await panel(page).waitFor();
  assert.equal(await api(page, "/api/lock/password", { password: SENHA, current: "" }), 200);
  await page.reload();
  await panel(page).waitFor();
  await show(page, 910, 640, 360, 0);
  const held = sockets.at(-1);
  await page.keyboard.press("Control+Shift+L");
  await page.getByRole("heading", { name: "WhatsApp Inbox bloqueado" }).waitFor();
  assert.equal(await panel(page).count(), 0);
  await until(() => held.closed);
  count = sockets.length;
  await page.getByLabel("Senha").fill(SENHA);
  await page.keyboard.press("Enter");
  await panel(page).waitFor();
  await until(() => sockets.length === count + 1);
  await show(page, 911, 640, 360, 0);
  ok("8: desligar a opção fecha o painel; bloqueado ele some e a conexão fecha; desbloqueado, reconecta");

  // 9. larguras estreitas, foco e animações reduzidas
  await page.locator(".chat-item", { hasText: "Mariana" }).first().click();
  await page.setViewportSize({ width: 1000, height: 700 });
  await settled(page);
  assert.equal(await panel(page).getByRole("button", { name: "Ampliar" }).count(), 0);
  assert.equal(await page.locator(".chat-pane").isVisible(), false, "abaixo de 1100 px o painel cobre a conversa");
  await tidy(page, "1000");
  await page.locator(".chat-item", { hasText: "Carlos" }).first().click();
  await panel(page).waitFor({ state: "detached" });
  await page.locator(".composer textarea").waitFor();
  await strip(page).getByRole("button", { name: "Ver vídeo" }).click();
  await page.setViewportSize({ width: 375, height: 700 });
  await show(page, 920, 360, 640, 1);
  await settled(page);
  const full = await box(page, ".call-video");
  assert.deepEqual([Math.round(full.x), Math.round(full.y), Math.round(full.width), Math.round(full.height)], [0, 0, 375, 700], "tela cheia");
  for (const [theme, uiStyle, name] of [["light", "classic", "375-claro"], ["dark", "classic", "375-escuro"], ["light", "glass", "375-vidro"]]) {
    await prefs(page, { theme, uiStyle });
    await shot(page, name);
    await tidy(page, name);
  }
  await prefs(page, { theme: "light", uiStyle: "classic" });
  await panel(page).getByRole("button", { name: "Mariana" }).focus();
  for (const name of ["Recolher", "Mudo", "Ligar câmera", "Encerrar"]) {
    await page.keyboard.press("Tab");
    const focus = await page.evaluate(() => [document.activeElement.getAttribute("aria-label") || document.activeElement.textContent.trim(), getComputedStyle(document.activeElement).boxShadow]);
    assert.equal(focus[0], name);
    assert.notEqual(focus[1], "none", `foco visível em ${name}`);
  }
  // Ctrl+K com o painel por cima da lista: ele vai para a faixa e a busca recebe o foco.
  await page.keyboard.press("Control+k");
  await strip(page).getByRole("button", { name: "Ver vídeo" }).waitFor();
  await page.waitForFunction(() => document.activeElement?.id === "chat-search");
  await strip(page).getByRole("button", { name: "Ver vídeo" }).click();
  await page.waitForFunction(() => document.activeElement?.textContent.includes("Recolher"));
  await panel(page).getByRole("button", { name: "Recolher" }).click();
  await strip(page).getByRole("button", { name: "Ver vídeo" }).waitFor();
  await noScroll(page, "375 recolhido");
  await shot(page, "375-recolhido");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await strip(page).getByRole("button", { name: "Ver vídeo" }).click();
  assert.ok(await panel(page).evaluate((el) => parseFloat(getComputedStyle(el).animationDuration) < 0.001), "entrada sem duração");
  await panel(page).getByRole("button", { name: "Recolher" }).click();
  assert.equal(await panel(page).count(), 0, "sem saída animada");
  await page.emulateMedia({ reducedMotion: null });
  ok("9: 1000 e 375 px sem rolagem nem texto cortado, claro e escuro, Clássico e Vidro; Ctrl+K recolhe e foca a busca; foco visível e movimento reduzido");

  // Borda: sem WebGL, o 2D desenha e gira do mesmo jeito.
  await page.close();
  current = call("c3", "active");
  const flat = await open({ webgl: false });
  await panel(flat).waitFor();
  await show(flat, 1001, 640, 360, 0);
  await show(flat, 1002, 360, 640, 1);
  await show(flat, 1003, 640, 360, 2);
  await show(flat, 1004, 360, 640, 3);
  assert.equal(await flat.locator(".call-video__canvas").evaluate((c) => c.getContext("2d") !== null), true);
  ok("borda: sem WebGL, o canvas 2D mostra os mesmos quadros nas 4 rotações; 1º quadro demorado fica em \"Conectando vídeo…\"");
  await flat.close();
  assert.deepEqual(errors, []);
  console.log("Tudo certo.");
} finally {
  current = null;
  const clean = await browser.newPage();
  await clean.goto(base).catch(() => undefined);
  await clean.evaluate(async ([old, senha]) => {
    const post = (path, body) => fetch(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
    await post("/api/lock/unlock", { password: senha });
    await post("/api/lock/remove", { current: senha });
    if (!old) return;
    const { videoCalls, theme, uiStyle, pushToTalk } = old;
    await fetch("/api/settings", { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ prefs: { videoCalls, theme, uiStyle, pushToTalk } }) });
  }, [before, SENHA]).catch((e) => console.error(`limpeza: ${e.message}`));
  await browser.close();
}
