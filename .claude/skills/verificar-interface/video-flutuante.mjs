// A página da janela flutuante do vídeo (`/?janela=video`), no servidor Rust com WA_DISABLED=1 e o seed
// fictício. A chamada, as rotas, o EventSource, o WebSocket e o `invoke` do Tauri são simulados; a ponte
// é a de verdade (rust/inbox-desktop/src/bridge.js). Cada quadro leva um número em blocos, lido do canvas.
// Uso: PLAYWRIGHT_CORE=<pasta do playwright-core> PORT=38314 node video-flutuante.mjs <saída>
//   SO=1,4 roda só esses; CONTINUA=1 não para no primeiro que falhar.
import assert from "node:assert/strict";
import { mkdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_CORE ?? "playwright-core");
const out = process.argv[2] ?? ".verificacao/video-flutuante";
// 127.0.0.1: a ponte do app só se instala nesse endereço.
const base = `http://127.0.0.1:${process.env.PORT ?? 38291}`;
const BRIDGE = readFileSync(new URL("../../../rust/inbox-desktop/src/bridge.js", import.meta.url), "utf8");
mkdirSync(out, { recursive: true });

const jid = "5511990000001@s.whatsapp.net";
const call = (extra = {}) => ({
  id: "c1", peer: jid, chatJid: jid, name: "Mariana", direction: "in", state: "active", muted: false,
  startedAt: Date.now() - 167_000, endReason: null, video: true, ...extra,
});
/** Como o servidor manda a chamada de conversa trancada com a pasta fechada. */
const hidden = () => {
  const { video, ...c } = call();
  return { ...c, name: null, peer: "", chatJid: "" };
};

function frame(number, width = 320, height = 240) {
  const chroma = (width / 2) * (height / 2);
  const data = Buffer.alloc(16 + width * height + 2 * chroma);
  [width, height, 0, number].forEach((n, i) => data.writeUInt32LE(n, i * 4));
  for (let y = 0; y < height; y++)
    for (let x = 0; x < width; x++) {
      const bit = x < 128 && y < 32 ? (number >> ((y >> 4) * 8 + (x >> 4))) & 1 : null;
      const face = (x - width / 2) ** 2 + (y - height / 2) ** 2 < (height * 0.3) ** 2;
      data[16 + y * width + x] = bit === null ? (face ? 170 : 70) : bit ? 235 : 16;
    }
  data.fill(128, 16 + width * height);
  return data;
}

const browser = await chromium.launch();
const errors = [];
let fake;
let context;
let page;
const wait = (ms) => new Promise((done) => setTimeout(done, ms));

async function open({ current = call(), locked = false, theme = "light", bridge = true, refuse = false, path = "/?janela=video", viewport = { width: 320, height: 220 } } = {}) {
  await context?.close();
  fake = { current, locked, refuse, posts: [], sockets: 0, pages: 0, fail: null, number: 7, hold: false, held: [], calls: null };
  context = await browser.newContext({ viewport, locale: "pt-BR" });
  await context.addInitScript((t) => !localStorage.getItem("inbox:theme") && localStorage.setItem("inbox:theme", t), theme);
  await context.addInitScript(() => {
    const real = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (kind, options) {
      return real.call(this, kind, kind === "webgl" ? { ...options, preserveDrawingBuffer: true } : options);
    };
    window.__sse = {};
    window.EventSource = class {
      constructor() {
        setTimeout(() => this.onopen?.(), 0);
      }
      addEventListener(type, fn) {
        window.__sse[type] = (data) => fn({ data: JSON.stringify(data) });
      }
      close() {}
    };
    window.__invoked = [];
  });
  if (bridge) {
    await context.addInitScript(() => {
      // A página principal lê estas duas respostas ao abrir.
      const answers = { "update:get": { status: "idle" }, "app:info": { version: "0.0.0", packaged: false } };
      window.__TAURI_INTERNALS__ = { invoke: async (cmd, { channel }) => (window.__invoked.push(`${cmd} ${channel}`), answers[channel] ?? null) };
    });
    await context.addInitScript({ content: BRIDGE });
  }
  context.on("page", () => fake.pages++);
  page = await context.newPage();
  page.on("pageerror", (e) => errors.push(e.message));
  page.setDefaultTimeout(8000);
  await page.route("**/api/lock", (r) => r.fulfill({ json: { locked: fake.locked, enabled: fake.locked, autoLockMinutes: 0 } }));
  await page.route("**/api/calls", async (r) => {
    // `calls`: segura a resposta até o roteiro soltar.
    await fake.calls;
    await r.fulfill({ json: { supported: true, current: fake.current, devices: [], device: null } });
  });
  await page.route("**/api/calls/*/hangup", (r) => {
    fake.posts.push(new URL(r.request().url()).pathname);
    if (fake.fail) return r.fulfill({ status: 500, json: { error: fake.fail } });
    fake.current = { ...fake.current, state: "ended", endReason: "hangup" };
    return r.fulfill({ json: fake.current });
  });
  await page.routeWebSocket("**/api/calls/video", (ws) => {
    fake.sockets++;
    if (fake.refuse) return void ws.close();
    let closed = false;
    ws.onClose(() => (closed = true));
    const answer = () => !closed && ws.send(frame(fake.number));
    // `hold`: o contato não manda imagem; o pedido fica esperando.
    ws.onMessage(() => (fake.hold ? fake.held.push(answer) : setTimeout(answer, 60)));
  });
  await page.goto(base + path);
}

const root = () => page.locator(".call-float");
const button = (name) => page.getByRole("button", { name, exact: true });
const invoked = () => page.evaluate(() => window.__invoked);
const asked = async (what) => (await invoked()).filter((i) => i === `bridge ${what}`).length;
const sse = (type, data) => page.evaluate(([t, d]) => window.__sse[t](d), [type, data]);
const status = (text) => page.locator(".call-float [role=status]").filter({ hasText: text }).waitFor();
/** O número desenhado no canvas é o da imagem do contato. */
const showsContact = (number = 7) =>
  page.waitForFunction((n) => {
    const canvas = document.querySelector(".call-float canvas");
    if (!canvas?.width || canvas.hidden) return false;
    const copy = document.createElement("canvas");
    [copy.width, copy.height] = [canvas.width, canvas.height];
    const context = copy.getContext("2d");
    context.drawImage(canvas, 0, 0);
    let read = 0;
    for (let bit = 0; bit < 16; bit++) if (context.getImageData((bit % 8) * 16 + 8, (bit >> 3) * 16 + 8, 1, 1).data[1] > 128) read |= 1 << bit;
    return read === n;
  }, number);
const shot = async (name) => {
  await page.mouse.move(1, 1);
  await wait(150);
  await page.screenshot({ path: `${out}/video-flutuante-${name}.png` });
};
async function tidy(where) {
  const bad = await page.evaluate(() => {
    const scroll = document.documentElement.scrollWidth > innerWidth || document.documentElement.scrollHeight > innerHeight;
    const clipped = [...document.querySelectorAll(".call-float button, .call-float span")].filter((el) => {
      const r = el.getBoundingClientRect();
      if (!r.width) return false;
      const cut = !el.matches(".call-float__name, .call-float__error") && el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1;
      return cut || r.left < -0.5 || r.top < -0.5 || r.right > innerWidth + 0.5 || r.bottom > innerHeight + 0.5;
    }).map((el) => el.outerHTML.slice(0, 80));
    return scroll ? ["rolagem", ...clipped] : clipped;
  });
  assert.deepEqual(bad, [], where);
}

const steps = {
  async 1() {
    await open();
    await showsContact();
    assert.equal(await page.getByRole("img", { name: "Vídeo de Mariana" }).count(), 1);
    assert.equal(await page.locator(".call-float__name").innerText(), "Mariana");
    assert.equal(await button("Voltar").count(), 1);
    assert.equal(await button("Encerrar").count(), 1);
    // Só a flutuante: sem lista, conversa, miniatura própria nem o app por baixo.
    assert.equal(await page.locator(".app, .chat-item, .call-video__own").count(), 0);
    assert.equal(await root().getAttribute("data-tauri-drag-region"), "deep");
    assert.deepEqual((await invoked()).filter((i) => i.includes("video:")), []);
    return "vídeo do contato (quadro 7), nome, Voltar e Encerrar; o app não é montado";
  },
  async 2() {
    await open();
    await showsContact();
    await button("Voltar").click();
    assert.equal(await asked("video:back"), 1);
    await page.keyboard.press("Escape");
    assert.equal(await asked("video:back"), 2);
    fake.fail = "Falha de teste.";
    await button("Encerrar").click();
    await page.getByRole("alert").filter({ hasText: "Falha de teste." }).waitFor();
    fake.fail = null;
    await button("Encerrar").click();
    await status("Chamada encerrada");
    assert.deepEqual(fake.posts, ["/api/calls/c1/hangup", "/api/calls/c1/hangup"]);
    assert.equal(await asked("video:close"), 1);
    assert.equal(await page.locator(".call-float canvas").isHidden(), true);
    assert.equal(await button("Encerrar").count(), 0);
    return "Voltar e Esc pedem video:back; Encerrar chama a rota (erro aparece) e depois pede para fechar";
  },
  async 3() {
    // Conversa trancada: a imagem é recusada e a chamada vem sem nome.
    await open({ current: hidden(), refuse: true });
    await status("Conversa trancada");
    await wait(1500);
    assert.equal(fake.sockets, 0, "tentou abrir o vídeo de conversa trancada");
    assert.equal(await asked("video:close"), 1);
    assert.equal(await page.getByText("Mariana").count(), 0);
    // Pasta fechada com a janela aberta: o socket cai e a página confere de novo.
    await open();
    await showsContact();
    fake.current = hidden();
    await sse("locked-folder", { open: false });
    await status("Conversa trancada");
    assert.equal(await page.locator(".call-float canvas").isHidden(), true);
    assert.equal(await page.getByText("Mariana").count(), 0);
    // A imagem sai na hora do aviso, sem esperar a resposta das rotas nem o socket cair.
    for (const [event, data] of [["chat-hidden", { jid }], ["locked-folder", { open: false }]]) {
      await open();
      await showsContact();
      let release;
      fake.calls = new Promise((done) => (release = done));
      fake.current = hidden();
      await sse(event, data);
      await page.locator(".call-float canvas").waitFor({ state: "hidden", timeout: 1000 });
      assert.equal(await page.getByText("Mariana").count(), 0, event);
      assert.equal(await asked("video:close"), 0, "pediu para fechar antes de saber");
      release();
      await status("Conversa trancada");
    }
    // Bloqueado, ao abrir e com ela aberta.
    await open({ locked: true, refuse: true });
    await status("App bloqueado");
    await wait(1500);
    assert.equal(fake.sockets, 0, "tentou abrir o vídeo com o app bloqueado");
    assert.equal(await asked("video:close"), 1);
    assert.equal(await button("Encerrar").count(), 0);
    await open();
    await showsContact();
    await sse("lock", { locked: true });
    await status("App bloqueado");
    assert.equal(await page.locator(".call-float canvas").isHidden(), true);
    // Recusa sem explicação nas rotas: poucas tentativas, depois desiste.
    await open({ refuse: true });
    await page.locator(".call-float [role=status]").filter({ hasText: "Vídeo indisponível" }).waitFor({ timeout: 25_000 });
    const tries = fake.sockets;
    await wait(3000);
    assert.equal(tries, 6);
    assert.equal(fake.sockets, tries, "seguiu tentando");
    assert.equal(await asked("video:close"), 1);
    return "trancada e bloqueado não abrem o socket e pedem para fechar; recusa sem motivo desiste após 6 tentativas";
  },
  async 4() {
    await open();
    await showsContact();
    fake.hold = true;
    await sse("call", call({ peerCameraOff: true }));
    await status("Câmera desligada");
    assert.equal(await page.locator(".call-float canvas").isHidden(), true);
    assert.equal(await page.locator(".call-float__avatar").count(), 1);
    assert.equal(await asked("video:close"), 0, "quem decide fechar por isso é o app");
    await shot("camera-desligada");
    await sse("call", call());
    await status("Conectando vídeo…");
    await wait(300);
    assert.equal(await page.locator(".call-float canvas").isHidden(), true, "o quadro de antes de desligar voltou");
    fake.number = 8;
    fake.hold = false;
    fake.held.splice(0).forEach((answer) => answer());
    await showsContact(8);
    return "avatar e aviso; religada, só o quadro novo aparece";
  },
  async 5() {
    for (const [theme, name] of [["light", "claro"], ["dark", "escuro"]]) {
      await open({ theme });
      await showsContact();
      assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), theme);
      await tidy(name);
      await shot(name);
      await page.keyboard.press("Tab");
      assert.equal(await page.evaluate(() => document.activeElement.textContent.trim()), "Voltar");
      assert.notEqual(await button("Voltar").evaluate((el) => getComputedStyle(el).boxShadow), "none", "foco sem anel");
      await page.screenshot({ path: `${out}/video-flutuante-foco-${name}.png` });
      await page.keyboard.press("Tab");
      assert.equal(await page.evaluate(() => document.activeElement.textContent.trim()), "Encerrar");
    }
    await open({ current: call({ name: "Maria Antonieta de Albuquerque e Vasconcelos Figueiredo" }) });
    await showsContact();
    await tidy("nome longo");
    await sse("call", call({ peerCameraOff: true }));
    await status("Câmera desligada");
    await tidy("câmera desligada");
    // Tema trocado no Inbox (outra página, mesma origem) vale na janela aberta.
    const other = await context.newPage();
    await other.goto(`${base}/?janela=video`);
    await other.evaluate(() => localStorage.setItem("inbox:theme", "dark"));
    await page.waitForFunction(() => document.documentElement.dataset.theme === "dark");
    return "320×220 sem corte nem rolagem, claro e escuro, foco visível, tema acompanha";
  },
  async 6() {
    const app = { path: "/", viewport: { width: 1280, height: 800 } };
    const blurInCall = async () => {
      await page.locator(".chat-item").first().waitFor();
      await sse("call", call());
      await page.locator(".call-bar").waitFor();
      await page.evaluate(() => window.dispatchEvent(new Event("blur")));
      await wait(1000);
      assert.equal(fake.pages, 1, "abriu outra janela");
      assert.equal(await page.locator(".call-float").count(), 0);
    };
    await open({ ...app, bridge: false });
    await blurInCall();
    // Com a ponte: quem decide é o app, a página principal não pede nada sobre a flutuante.
    await open(app);
    await blurInCall();
    assert.ok((await invoked()).length, "a ponte não foi usada");
    assert.deepEqual((await invoked()).filter((i) => i.includes("video:")), []);
    // A página da flutuante aberta à mão, sem o app: os botões não quebram.
    await open({ bridge: false });
    await showsContact();
    await button("Voltar").click();
    await page.keyboard.press("Escape");
    return "a página principal não abre janela nem pede video:* ao perder o foco, com e sem a ponte; a da flutuante não quebra sem o app";
  },
};

const only = process.env.SO?.split(",");
let failed = 0;
for (const [n, run] of Object.entries(steps)) {
  if (only && !only.includes(n)) continue;
  try {
    const what = await run();
    assert.deepEqual(errors, [], "erros na página");
    console.log(`ok ${n} — ${what}`);
  } catch (e) {
    failed++;
    console.log(`FALHOU ${n}: ${e.message.split("\n").slice(0, 6).join("\n")}`);
    errors.length = 0;
    if (!process.env.CONTINUA) break;
  }
}
await browser.close();
console.log(failed ? `${failed} falharam.` : "Tudo certo.");
process.exit(failed ? 1 : 0);
