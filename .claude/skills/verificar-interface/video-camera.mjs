// A própria câmera na chamada e o pedido de vídeo (fatia 4), no servidor Rust com WA_DISABLED=1 e o seed
// fictício. A chamada, as rotas, a lista de câmeras e os dois WebSockets são simulados na página, seguindo
// docs/features/chamadas-voz-video/contrato.md; cada quadro leva um número em blocos, lido de volta do canvas.
// Uso: PLAYWRIGHT_CORE=<pasta do playwright-core> PORT=38312 node video-camera.mjs <saída>
//   SO=3,6 roda só esses cenários; CONTINUA=1 não para no primeiro que falhar.
// Devolve no fim as preferências que mudou e remove a senha do bloqueio. Use uma pasta de dados descartável.
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_CORE ?? "playwright-core");
const out = process.argv[2] ?? ".verificacao/video-camera";
const base = `http://localhost:${process.env.PORT ?? 38291}`;
const SENHA = "video-teste-1";
mkdirSync(out, { recursive: true });

const jid = "5511990000001@s.whatsapp.net";
const CAMERAS = [{ id: "cam-a", name: "Webcam integrada" }, { id: "cam-b", name: "Câmera USB HD" }];
const NUMBER = { "cam-a": 1001, "cam-b": 2002, contato: 7 };
const REASON = "Não foi possível abrir a câmera. Veja se outro programa a usa e confira Configurações do Windows → Privacidade → Câmera.";

// ---- chamada e servidor simulados
let fake;
const reset = () =>
  (fake = {
    current: null,
    cameras: CAMERAS,
    device: "cam-a",
    posts: [],
    sockets: { video: [], "own-video": [] },
    refuseOwn: false,
    /** Resposta das rotas no lugar da normal: `{ status, error }`. */
    fail: null,
    delay: 0,
  });

const call = (id, state, extra = {}) => ({
  id, peer: jid, chatJid: jid, name: "Mariana", direction: "in", state, muted: false,
  startedAt: state === "active" ? Date.now() - 167_000 : null, endReason: null, ...extra,
});
/** Chamada de conversa trancada com a pasta fechada, como o servidor manda: sem nome, número nem vídeo. */
const hidden = ({ video, peerCameraOff, videoRequest, ...c }) => ({ ...c, name: null, peer: "", chatJid: "" });

/** Quadro I420 cinza com o número em 16 blocos no canto de cima. */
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
let page;

const emit = async (next) => {
  fake.current = next.state === "ended" ? null : next;
  await page.evaluate((c) => window.__sse.call(c), next);
};

async function open({ viewport = { width: 1280, height: 800 } } = {}) {
  await page?.context().close();
  const context = await browser.newContext({ viewport, locale: "pt-BR" });
  page = await context.newPage();
  page.on("pageerror", (e) => errors.push(e.message));
  page.setDefaultTimeout(8000);
  await page.addInitScript(() => {
    const real = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (kind, options) {
      return real.call(this, kind, kind === "webgl" ? { ...options, preserveDrawingBuffer: true } : options);
    };
    window.__sse = {};
    window.EventSource = class {
      constructor() {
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
  });
  await page.route(/\/api\/(state|settings)$/, async (r) => {
    const res = await r.fetch({ maxRetries: 2 });
    const json = await res.json();
    json.connection.status = "conectado";
    await r.fulfill({ response: res, json });
  });
  await page.route("**/api/profile/**", (r) => r.fulfill({ json: { about: null, aboutAt: null, blocked: false, group: null } }));
  await page.route("**/api/calls", (r) => r.fulfill({ json: { supported: true, current: fake.current, devices: [], device: null } }));
  await page.route("**/api/calls/cameras", (r) => r.fulfill({ json: { cameras: fake.cameras } }));
  await page.route(/\/api\/(chats\/[^/]+\/call|calls\/[^/]+\/(accept|reject|hangup|mute|camera|video))$/, async (r) => {
    const parts = new URL(r.request().url()).pathname.split("/");
    const action = parts.at(-1);
    const body = r.request().postDataJSON() ?? {};
    fake.posts.push({ action, ...body });
    if (fake.delay && (action === "camera" || action === "video")) await new Promise((done) => setTimeout(done, fake.delay));
    if (fake.fail) return r.fulfill({ status: fake.fail.status, json: { error: fake.fail.error } });
    const now = fake.current;
    if (action === "call") fake.current = call("out", "calling", { direction: "out", ...(body.video && { video: true, camera: "starting" }) });
    if (action === "accept") fake.current = { ...now, state: "active", startedAt: Date.now(), ...(now.video && body.camera !== false && { camera: "on" }) };
    if (action === "mute") fake.current = { ...now, muted: body.muted };
    if (action === "hangup") fake.current = { ...now, state: "ended", endReason: "hangup", camera: undefined, video: undefined };
    if (action === "camera") {
      if (body.id) fake.device = body.id;
      fake.current = { ...now, camera: body.on ? "starting" : undefined, cameraReason: undefined, ...(!body.on && now.videoRequest === "out" && { videoRequest: undefined }) };
    }
    // Pedir e aceitar não levam id: o servidor abre a das Configurações.
    if (action === "video") fake.device = "cam-a";
    if (action === "video")
      fake.current = body.accept
        ? { ...now, video: true, videoRequest: undefined, camera: "starting" }
        : { ...now, videoRequest: "out", camera: "starting", cameraReason: undefined };
    await r.fulfill({ json: fake.current });
  });
  for (const kind of ["video", "own-video"]) {
    await page.routeWebSocket(`**/api/calls/${kind}`, (ws) => {
      const socket = { ws, closed: false, asks: 0 };
      fake.sockets[kind].push(socket);
      ws.onClose(() => (socket.closed = true));
      ws.onMessage(() => {
        socket.asks++;
        const number = kind === "video" ? NUMBER.contato : NUMBER[fake.device];
        setTimeout(() => !socket.closed && ws.send(frame(number)), 60);
      });
      if (kind === "own-video" && fake.refuseOwn) {
        socket.closed = true;
        void ws.close();
      }
    });
  }
  await page.goto(base);
  await page.locator(".chat-item").first().waitFor();
}

const prefs = async (patch) => {
  await page.evaluate(async (p) => {
    const res = await fetch("/api/settings", { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ prefs: p }) });
    if (!res.ok) throw new Error(await res.text());
    const state = await res.json();
    state.connection.status = "conectado";
    window.__sse.state(state);
  }, patch);
};
const panel = () => page.locator(".call-video");
const strip = () => page.locator(".call-bar");
const own = () => page.locator(".call-video__own");
const button = (scope, name) => scope.getByRole("button", { name, exact: true });
const picker = () => page.getByRole("combobox", { name: "Trocar câmera" });
const last = (kind) => fake.sockets[kind].at(-1);
const sent = () => fake.posts.map(({ action, ...body }) => [action, body]);
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
/** O número desenhado no canvas é o da imagem esperada. */
const shows = (selector, number) =>
  page.waitForFunction(([s, n]) => {
    const canvas = document.querySelector(s);
    if (!canvas?.width || canvas.hidden) return false;
    const copy = document.createElement("canvas");
    [copy.width, copy.height] = [canvas.width, canvas.height];
    const context = copy.getContext("2d");
    context.drawImage(canvas, 0, 0);
    let read = 0;
    for (let bit = 0; bit < 16; bit++) if (context.getImageData((bit % 8) * 16 + 8, (bit >> 3) * 16 + 8, 1, 1).data[1] > 128) read |= 1 << bit;
    return read === n;
  }, [selector, number]);
const ownShows = (camera) => shows(".call-video__own-canvas", NUMBER[camera]);
/** Espera a tela aplicar o que mudou e as animações que terminam acabarem. */
const settled = async () => {
  await wait(100);
  await page.evaluate(() => Promise.all(document.getAnimations().filter((a) => a.effect?.getTiming().iterations !== Infinity).map((a) => a.finished.catch(() => {}))));
};
const shot = async (name) => (await page.mouse.move(1, 1), await settled(), page.screenshot({ path: `${out}/propria-${name}.png`, style: ".toasts { visibility: hidden }" }));
/** Uma chamada de vídeo em curso com a própria câmera ligada, já no painel. */
async function videoCall(id = "c1", extra = {}) {
  await emit(call(id, "active", { video: true, camera: "on", ...extra }));
  await panel().waitFor();
}
/** Sem rolagem horizontal, texto cortado, controle fora da tela ou botão sem nome. */
async function tidy(where) {
  await settled();
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `rolagem horizontal: ${where}`);
  const bad = await page.evaluate(() =>
    [...document.querySelectorAll(".call-video, .call-bar")].flatMap((root) => [...root.querySelectorAll("button, p, span, select, label")]).filter((el) => {
      const r = el.getBoundingClientRect();
      if (!r.width || el.matches(".sr-only") || el.closest(".sr-only")) return false;
      const clipped = !el.matches(".call-video__name, .call-bar__text, .call-bar__name, select") && el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1;
      const unnamed = el.matches("button") && !(el.getAttribute("aria-label") || el.textContent.trim());
      return clipped || unnamed || r.left < -0.5 || r.right > innerWidth + 0.5 || r.bottom > innerHeight + 0.5;
    }).map((el) => el.outerHTML.slice(0, 90)));
  assert.deepEqual(bad, [], `texto cortado, fora da tela ou botão sem nome: ${where}`);
}
/** Tab a partir de `from` passa por `names` na ordem, com o foco à vista. */
async function tabs(from, names) {
  await from.focus();
  for (const name of names) {
    await page.keyboard.press("Tab");
    const [label, ring, plain] = await page.evaluate(() => {
      const el = document.activeElement;
      const styled = el.matches("select") ? el.closest("label") : el;
      const focused = getComputedStyle(styled).boxShadow;
      el.blur();
      const resting = getComputedStyle(styled).boxShadow;
      el.focus({ focusVisible: true });
      return [el.getAttribute("aria-label") || el.textContent.trim(), focused, resting];
    });
    assert.equal(label, name);
    assert.notEqual(ring, plain, `foco visível em ${name}`);
  }
}

/** Enter no botão, com o foco nele. */
const press = async (locator) => (await locator.focus(), await page.keyboard.press("Enter"));
/** O controle sumiu: o foco foi para o botão de câmera ou o Mudo, não para o `body`. */
const homed = async (after) => {
  await page.waitForFunction(() => document.activeElement?.hasAttribute("data-focus-home"), null, { timeout: 3000 })
    .catch(() => assert.fail(`o foco se perdeu depois de ${after}`));
};

const scenarios = [];
const scenario = (number, title, run) => scenarios.push({ number, title, run });

scenario(1, "\"Ligar com vídeo\" no cabeçalho liga com video: true e o painel abre já chamando, com a miniatura", async () => {
  await button(page.locator(".chat-pane"), "Ligar (voz)").waitFor();
  await button(page.locator(".chat-pane"), "Ligar com vídeo").click();
  await panel().getByText("Vídeo · chamando").waitFor();
  assert.deepEqual(sent(), [["call", { video: true }]]);
  await own().getByText("Abrindo câmera…").waitFor();
  assert.equal(fake.sockets["own-video"].length, 0, "não conecta antes de a câmera abrir");
  await emit({ ...fake.current, camera: "on" });
  await ownShows("cam-a");
  const mirror = await page.locator(".call-video__own-canvas").evaluate((el) => new DOMMatrix(getComputedStyle(el).transform).a);
  assert.equal(mirror, -1, "miniatura espelhada");
  assert.equal(fake.sockets.video.length, 0, "o vídeo do contato só abre com a chamada ativa");
  assert.equal(await button(panel(), "Mudo").count(), 0);
  await panel().getByRole("button", { name: "Recolher" }).click();
  await button(strip(), "Ver vídeo").click();
  await ownShows("cam-a");
  await emit({ ...fake.current, state: "active", startedAt: Date.now() });
  await shows(".call-video__canvas", NUMBER.contato);
  await button(panel(), "Mudo").waitFor();
});

scenario(2, "atender vídeo mostra a miniatura; o botão desliga e religa; clique duplo e teclado", async () => {
  await emit(call("c2", "ringing", { video: true }));
  await button(strip(), "Atender").click();
  await ownShows("cam-a");
  await shot("miniatura-claro");
  await prefs({ theme: "dark" });
  await shot("miniatura-escuro");
  await prefs({ theme: "light" });
  const socket = last("own-video");
  await button(panel(), "Desligar câmera").click();
  await own().waitFor({ state: "detached" });
  assert.deepEqual(sent().at(-1), ["camera", { on: false }]);
  for (let i = 0; i < 40 && !socket.closed; i++) await wait(50);
  assert.ok(socket.closed, "desligada, a conexão fecha");
  await shows(".call-video__canvas", NUMBER.contato);
  await button(panel(), "Ligar câmera").click();
  assert.deepEqual(sent().at(-1), ["camera", { on: true }]);
  await emit({ ...fake.current, camera: "on" });
  await ownShows("cam-a");
  // Dois Enter com a rota lenta: um pedido só, para desligar e para ligar.
  let count;
  for (const [name, on] of [["Desligar câmera", false], ["Ligar câmera", true]]) {
    fake.delay = 700;
    count = fake.posts.length;
    await button(panel(), name).focus();
    await page.keyboard.press("Enter");
    await page.keyboard.press("Enter");
    await wait(1100);
    assert.deepEqual(sent().slice(count), [["camera", { on }]], `dois Enter em ${name} = um pedido`);
    fake.delay = 0;
  }
  await emit({ ...fake.current, camera: "on" });
  await button(panel(), "Desligar câmera").click();
  await button(panel(), "Ligar câmera").waitFor();
  // Ligar e desligar em seguida, com o ligar ainda no ar: o desligar vai.
  fake.delay = 900;
  count = fake.posts.length;
  await press(button(panel(), "Ligar câmera"));
  await emit({ ...fake.current, camera: "starting" });
  await press(button(panel(), "Desligar câmera"));
  await wait(1500);
  assert.deepEqual(sent().slice(count), [["camera", { on: true }], ["camera", { on: false }]]);
  await button(panel(), "Ligar câmera").waitFor();
  assert.equal(await own().count(), 0, "a resposta do ligar, velha, não religa na tela");
  // E com a rota rápida, o 2º clique não desfaz o 1º.
  fake.delay = 0;
  count = fake.posts.length;
  await button(panel(), "Ligar câmera").dblclick({ delay: 150 });
  await wait(500);
  assert.deepEqual(sent().slice(count), [["camera", { on: true }]]);
  await button(panel(), "Desligar câmera").focus();
  await page.keyboard.press("Enter");
  await button(panel(), "Ligar câmera").waitFor();
  assert.ok(await button(panel(), "Ligar câmera").evaluate((el) => el === document.activeElement), "o foco fica no botão");
  // Evento mais novo que a resposta: a tela fica com o evento.
  fake.delay = 600;
  await press(button(panel(), "Ligar câmera"));
  await emit({ ...fake.current, camera: "unavailable", cameraReason: REASON });
  await wait(1100);
  assert.equal(await panel().getByText(REASON).count(), 1, "a resposta atrasada não apaga o aviso");
  assert.equal(await own().count(), 0);
  // Com o pedido de câmera pendurado, Encerrar e Mudo seguem valendo.
  fake.delay = 4000;
  await press(button(panel(), "Ligar câmera"));
  await wait(200);
  assert.ok(await button(panel(), "Mudo").isEnabled(), "Mudo habilitado");
  assert.ok(await button(panel(), "Encerrar").isEnabled(), "Encerrar habilitado");
  await button(panel(), "Encerrar").click();
  assert.equal(fake.posts.at(-1).action, "hangup");
  await panel().waitFor({ state: "detached" });
});

scenario(3, "trocar de câmera com 2 ou mais; com 1 o controle não aparece", async () => {
  await videoCall();
  await ownShows("cam-a");
  assert.equal(await picker().inputValue(), "cam-a");
  const count = fake.sockets["own-video"].length;
  await picker().selectOption("cam-b");
  assert.deepEqual(sent().at(-1), ["camera", { on: true, id: "cam-b" }]);
  await emit({ ...fake.current, camera: "on" });
  await ownShows("cam-b");
  assert.equal(fake.sockets["own-video"].length, count, "a troca mantém a conexão");
  assert.equal(await picker().inputValue(), "cam-b");
  // A escolhida falha: o seletor continua, para dar para sair dela.
  await emit({ ...fake.current, camera: "unavailable", cameraReason: REASON });
  await panel().getByText(REASON).waitFor();
  await picker().selectOption("cam-a");
  assert.deepEqual(sent().at(-1), ["camera", { on: true, id: "cam-a" }]);
  await emit({ ...fake.current, camera: "on" });
  await ownShows("cam-a");
  await picker().selectOption("cam-b");
  await emit({ ...fake.current, camera: "on" });
  await ownShows("cam-b");
  // O vídeo acaba e eu peço outro: o pedido não leva id, então o seletor volta à das Configurações.
  await emit({ ...fake.current, video: undefined, camera: undefined });
  await button(strip(), "Pedir vídeo").click();
  await emit({ ...fake.current, video: true, videoRequest: undefined, camera: "on" });
  await ownShows("cam-a");
  assert.equal(await picker().inputValue(), "cam-a");
  await picker().selectOption("cam-b");
  await emit({ ...fake.current, camera: "on" });
  await ownShows("cam-b");
  // Desligar e religar volta na escolhida.
  await button(panel(), "Desligar câmera").click();
  await button(panel(), "Ligar câmera").click();
  assert.deepEqual(sent().at(-1), ["camera", { on: true, id: "cam-b" }]);
  // Chamada seguinte, com uma câmera só.
  await emit({ ...fake.current, state: "ended", endReason: "hangup" });
  await panel().waitFor({ state: "detached" });
  fake.cameras = CAMERAS.slice(0, 1);
  fake.device = "cam-a";
  await videoCall("c3b");
  await ownShows("cam-a");
  await picker().waitFor({ state: "detached" });
});

scenario(4, "chamada de voz: \"Pedir vídeo\", aguardando, e volta ao normal sem resposta", async () => {
  await emit(call("c4", "active"));
  await press(button(strip(), "Pedir vídeo"));
  await homed("Pedir vídeo");
  assert.deepEqual(sent().at(-1), ["video", {}]);
  await strip().getByText("Aguardando resposta do vídeo").waitFor();
  assert.equal(await panel().count(), 0);
  assert.equal(await button(strip(), "Pedir vídeo").count(), 0);
  await shot("aguardando");
  await emit({ ...fake.current, camera: "on" });
  await press(button(strip(), "Cancelar pedido"));
  await homed("Cancelar pedido");
  assert.deepEqual(sent().at(-1), ["camera", { on: false }]);
  await button(strip(), "Pedir vídeo").click();
  await strip().getByText("Aguardando resposta do vídeo").waitFor();
  // O prazo do servidor: o pedido e a câmera somem.
  await emit({ ...fake.current, camera: undefined, videoRequest: undefined });
  await strip().getByText("Aguardando resposta do vídeo").waitFor({ state: "detached" });
  await button(strip(), "Pedir vídeo").waitFor();
  assert.equal(await strip().getByRole("button", { name: /câmera/ }).count(), 0);
});

scenario(5, "pedido do outro lado: Ignorar fecha o aviso, Aceitar abre o painel com a câmera", async () => {
  await emit(call("c5", "active"));
  await emit({ ...fake.current, videoRequest: "in" });
  await strip().getByText("Pedido de vídeo").waitFor();
  await shot("pedido-recebido");
  await press(button(strip(), "Ignorar"));
  await homed("Ignorar");
  await strip().getByText("Pedido de vídeo").waitFor({ state: "detached" });
  assert.deepEqual(sent(), [], "ignorar não manda nada");
  // O pedido vence; o próximo volta a perguntar e some sozinho quando o servidor o tira.
  await emit({ ...fake.current, videoRequest: undefined });
  await emit({ ...fake.current, videoRequest: "in" });
  await strip().getByText("Pedido de vídeo").waitFor();
  await emit({ ...fake.current, videoRequest: undefined });
  await strip().getByText("Pedido de vídeo").waitFor({ state: "detached" });
  await emit({ ...fake.current, videoRequest: "in" });
  await button(strip(), "Aceitar").click();
  assert.deepEqual(sent().at(-1), ["video", { accept: true }]);
  await panel().waitFor();
  await emit({ ...fake.current, camera: "on" });
  await ownShows("cam-a");
  await shows(".call-video__canvas", NUMBER.contato);
  // O outro lado encerra o vídeo: volta a voz. Um vídeo novo abre o painel mesmo se o anterior foi recolhido.
  await panel().getByRole("button", { name: "Recolher" }).click();
  await emit({ ...fake.current, video: undefined, camera: undefined });
  await button(strip(), "Pedir vídeo").waitFor();
  await emit({ ...fake.current, videoRequest: "in" });
  await button(strip(), "Aceitar").click();
  await panel().waitFor();
});

scenario(6, "sem câmera ou ocupada: o motivo aparece, a chamada e o vídeo do contato seguem", async () => {
  await videoCall("c6", { camera: "unavailable", cameraReason: REASON });
  await panel().getByRole("alert").getByText(REASON).waitFor();
  await shows(".call-video__canvas", NUMBER.contato);
  assert.equal(await own().count(), 0);
  assert.equal(await picker().count(), 1, "com duas câmeras, dá para trocar mesmo com defeito");
  await shot("indisponivel");
  await press(button(panel(), "Tentar de novo"));
  await homed("Tentar de novo no painel");
  assert.deepEqual(sent().at(-1), ["camera", { on: true }]);
  await panel().getByText(REASON).waitFor({ state: "detached" });
  // Recusas das rotas viram aviso, com a chamada na tela.
  for (const [status, error] of [[409, "A chamada ainda não foi atendida."], [423, "O app está bloqueado."], [501, "Chamadas não são suportadas."]]) {
    await emit({ ...fake.current, camera: undefined });
    fake.fail = { status, error };
    await button(panel(), "Ligar câmera").click();
    await panel().getByRole("alert").getByText(error).waitFor();
    await wait(400);
    assert.equal(await panel().getByText(error).count(), 1, `o aviso do ${status} continua`);
    fake.fail = null;
  }
  // Chamada de voz sem câmera: o motivo fica na faixa e tentar de novo pede o vídeo.
  await emit({ ...fake.current, state: "ended", endReason: "hangup" });
  await panel().waitFor({ state: "detached" });
  await emit(call("c6b", "active", { camera: "unavailable", cameraReason: "Nenhuma câmera encontrada." }));
  await strip().getByText("Nenhuma câmera encontrada.").waitFor();
  assert.equal(await button(strip(), "Pedir vídeo").count(), 0);
  await press(button(strip(), "Tentar de novo"));
  await homed("Tentar de novo na faixa");
  assert.deepEqual(sent().at(-1), ["video", {}]);
  // A conexão da própria imagem que cai é reaberta, até desistir.
  await emit({ ...fake.current, state: "ended", endReason: "hangup" });
  await videoCall("c6c");
  await ownShows("cam-a");
  let count = fake.sockets["own-video"].length;
  await last("own-video").ws.close();
  for (let i = 0; i < 40 && fake.sockets["own-video"].length === count; i++) await wait(50);
  await ownShows("cam-a");
  assert.equal(fake.sockets["own-video"].length, count + 1);
  count = fake.sockets["own-video"].length;
  fake.refuseOwn = true;
  await last("own-video").ws.close();
  await own().getByText("Sem imagem").waitFor({ timeout: 30_000 });
  // Sem conexão, a última imagem não fica parada como se fosse ao vivo.
  assert.equal(await page.locator(".call-video__own-canvas").isVisible(), false);
  const tried = fake.sockets["own-video"].length - count;
  assert.ok(tried >= 4 && tried <= 5, `tentativas: ${tried}`);
});

scenario(7, "opção desligada: nenhum controle novo", async () => {
  await prefs({ videoCalls: false });
  await button(page.locator(".chat-pane"), "Ligar (voz)").waitFor();
  assert.equal(await button(page, "Ligar com vídeo").count(), 0);
  const none = async (where) => {
    await settled();
    // O "tirar foto" do campo de mensagem também fala em câmera: só a chamada e o cabeçalho interessam.
    for (const scope of [".call-bar", ".call-video", ".chat-pane__actions"])
      assert.equal(await page.locator(scope).getByRole("button", { name: /vídeo|câmera|Aceitar|Ignorar|Tentar de novo|Cancelar pedido/i }).count(), 0, `${where}: ${scope}`);
    assert.equal(await panel().count() + (await page.locator(".call-bar__notice").count()), 0, where);
  };
  await emit(call("c7", "active"));
  await strip().getByRole("button", { name: "Encerrar" }).waitFor();
  await none("voz");
  await emit({ ...fake.current, videoRequest: "in" });
  await none("pedido");
  await emit({ ...fake.current, videoRequest: undefined, video: true, camera: "unavailable", cameraReason: REASON });
  await none("campos de vídeo");
  assert.equal(fake.sockets.video.length + fake.sockets["own-video"].length, 0);
});

scenario(8, "conversa trancada com a pasta fechada: sem imagem, sem reconexão, dá para desligar", async () => {
  await videoCall("c8");
  await ownShows("cam-a");
  const full = fake.current;
  const opened = () => fake.sockets.video.length + fake.sockets["own-video"].length;
  // A recusa da própria imagem chega antes do evento, com o painel ainda montado: tentativas espaçadas.
  let count = fake.sockets["own-video"].length;
  fake.refuseOwn = true;
  await last("own-video").ws.close();
  await wait(2500);
  const tried = fake.sockets["own-video"].length - count;
  assert.ok(tried >= 1 && tried <= 3, `tentativas com o painel montado: ${tried}`);
  assert.equal(await panel().count(), 1);
  // Fechar a pasta faz a tela reler a chamada (`inbox:agent-sync`), com uma tentativa ainda marcada.
  fake.current = hidden(full);
  await page.evaluate(() => window.dispatchEvent(new Event("inbox:agent-sync")));
  await panel().waitFor({ state: "detached" });
  count = opened();
  await button(strip(), "Desligar câmera").waitFor();
  assert.equal(await page.locator("canvas[role=img]").count(), 0, "nenhuma imagem");
  await wait(4500);
  assert.equal(opened(), count, "sem laço de reconexão");
  assert.equal(await button(strip(), "Pedir vídeo").count(), 0);
  await shot("trancada");
  // Abrir a pasta: relê e a imagem volta.
  fake.current = full;
  fake.refuseOwn = false;
  await page.evaluate(() => window.dispatchEvent(new Event("inbox:agent-sync")));
  await panel().waitFor();
  await ownShows("cam-a");
  await shows(".call-video__canvas", NUMBER.contato);
  fake.current = hidden(full);
  await page.evaluate(() => window.dispatchEvent(new Event("inbox:agent-sync")));
  await button(strip(), "Desligar câmera").click();
  assert.deepEqual(sent().at(-1), ["camera", { on: false }]);
  await button(strip(), "Desligar câmera").waitFor({ state: "detached" });
  // Painel recolhido continua recolhido depois de a pasta abrir de novo, na janela larga e na estreita.
  const sync = async (current) => {
    fake.current = current;
    await page.evaluate(() => window.dispatchEvent(new Event("inbox:agent-sync")));
    await wait(400);
  };
  for (const width of [1280, 1000]) {
    await page.setViewportSize({ width, height: 800 });
    await emit({ ...fake.current, state: "ended", endReason: "hangup" });
    await strip().waitFor({ state: "detached" });
    await videoCall(`r${width}`);
    const shown = fake.current;
    await panel().getByRole("button", { name: "Recolher" }).click();
    await panel().waitFor({ state: "detached" });
    await sync(hidden(shown));
    // Abrir outra conversa com o vídeo escondido não pode esquecer o "recolhido".
    await page.locator(".chat-item", { hasText: "Carlos" }).first().click();
    await sync(shown);
    await button(strip(), "Ver vídeo").waitFor();
    assert.equal(await panel().count(), 0, `continua recolhido em ${width}`);
  }
});

scenario(9, "bloquear o app tira a miniatura; desbloquear não religa a câmera", async () => {
  await page.evaluate((password) => fetch("/api/lock/password", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ password, current: "" }) }).then((r) => { if (!r.ok) throw new Error(r.status); }), SENHA);
  await page.reload();
  await page.locator(".chat-item").first().waitFor();
  await videoCall("c9");
  await ownShows("cam-a");
  const socket = last("own-video");
  await page.keyboard.press("Control+Shift+L");
  await page.getByRole("heading", { name: "WhatsApp Inbox bloqueado" }).waitFor();
  assert.equal(await own().count(), 0);
  for (let i = 0; i < 40 && !socket.closed; i++) await wait(50);
  assert.ok(socket.closed, "bloqueado, a conexão da própria imagem fecha");
  // O servidor desliga a câmera no bloqueio.
  fake.current = { ...fake.current, camera: undefined };
  const count = fake.sockets["own-video"].length;
  await page.getByLabel("Senha").fill(SENHA);
  await page.keyboard.press("Enter");
  await panel().waitFor();
  await button(panel(), "Ligar câmera").waitFor();
  await wait(800);
  assert.equal(await own().count(), 0);
  assert.deepEqual(sent().filter(([action]) => action === "camera" || action === "video"), []);
  assert.equal(fake.sockets["own-video"].length, count);
});

scenario(10, "1000 e 375 px, claro e escuro, Clássico e Vidro, teclado e movimento reduzido", async () => {
  const looks = ["classic", "glass"].flatMap((uiStyle) => ["light", "dark"].map((theme) => ({ uiStyle, theme })));
  for (const width of [1000, 375]) {
    await page.setViewportSize({ width, height: 700 });
    const each = async (what) => {
      for (const look of looks) {
        await prefs(look);
        await tidy(`${what}, ${width} px, ${look.uiStyle} ${look.theme}`);
      }
      await prefs({ theme: "light", uiStyle: "classic" });
    };
    // Cabeçalho da conversa.
    await button(page.locator(".chat-pane"), "Ligar com vídeo").waitFor();
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `cabeçalho ${width}`);
    const box = await button(page.locator(".chat-pane"), "Ligar com vídeo").boundingBox();
    assert.ok(box.x >= 0 && box.x + box.width <= width, `botão do cabeçalho na tela em ${width}`);
    const name = await page.locator(".chat-pane__name").evaluate((el) => el.clientWidth);
    assert.ok(name >= 70, `o nome no cabeçalho não encolhe demais em ${width} (${name} px)`);
    await shot(`cabecalho-${width}`);
    await videoCall(`p${width}`);
    await ownShows("cam-a");
    await each("painel com miniatura");
    await shot(`painel-${width}`);
    await tabs(panel().getByRole("button", { name: "Mariana" }), ["Recolher", "Trocar câmera", "Mudo", "Desligar câmera", "Encerrar"]);
    await emit({ ...fake.current, camera: "unavailable", cameraReason: REASON });
    await each("câmera indisponível");
    await shot(`indisponivel-${width}`);
    await tabs(panel().getByRole("button", { name: "Recolher" }), ["Tentar de novo", "Trocar câmera", "Mudo", "Ligar câmera", "Encerrar"]);
    await panel().getByRole("button", { name: "Recolher" }).click();
    await panel().waitFor({ state: "detached" });
    await each("faixa com o motivo");
    await emit({ ...fake.current, state: "ended", endReason: "hangup" });
    await strip().waitFor({ state: "detached" });
    await emit(call(`r${width}`, "active", { videoRequest: "in" }));
    await each("pedido recebido");
    await shot(`pedido-${width}`);
    await tabs(button(strip(), "Encerrar"), ["Ignorar", "Aceitar"]);
    await emit({ ...fake.current, videoRequest: "out", camera: "on" });
    await each("pedido meu");
    await tabs(button(strip(), "Encerrar"), ["Cancelar pedido"]);
    await emit({ ...fake.current, state: "ended", endReason: "hangup" });
    await strip().waitFor({ state: "detached" });
  }
  await page.emulateMedia({ reducedMotion: "reduce" });
  await videoCall("m1");
  assert.ok(await own().evaluate((el) => getComputedStyle(el).animationName === "none"), "miniatura sem animação");
});

let before = null;
let failed = 0;
const only = process.env.SO?.split(",").map(Number);
try {
  reset();
  await open();
  before = await page.evaluate(() => fetch("/api/state").then((r) => r.json()).then((s) => s.prefs));
  for (const { number, title, run } of scenarios) {
    if (only && !only.includes(number)) continue;
    reset();
    try {
      await open();
      await prefs({ videoCalls: true, theme: "light", uiStyle: "classic", camera: null, pushToTalk: { enabled: false, key: "F8" } });
      await page.locator(".chat-item", { hasText: "Mariana" }).first().click();
      await page.locator(".messages").waitFor();
      await run();
      console.log(`ok  ${number}: ${title}`);
    } catch (e) {
      failed++;
      console.log(`FALHOU  ${number}: ${title}\n        ${String(e.message).split("\n").slice(0, 4).join("\n        ")}`);
      await page.screenshot({ path: `${out}/falha-${number}.png` }).catch(() => undefined);
      if (!process.env.CONTINUA) break;
    } finally {
      // O cenário 9 cria a senha; os demais não podem herdá-la.
      await page.evaluate(async (password) => {
        const post = (path, body) => fetch(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
        await post("/api/lock/unlock", { password });
        await post("/api/lock/remove", { current: password });
      }, SENHA).catch(() => undefined);
    }
  }
  assert.deepEqual(errors, []);
  assert.equal(failed, 0, `${failed} cenário(s) falharam`);
  console.log("Tudo certo.");
} finally {
  if (before) {
    reset();
    await open().catch(() => undefined);
    const { videoCalls, theme, uiStyle, pushToTalk, camera } = before;
    await prefs({ videoCalls: !!videoCalls, theme, uiStyle, pushToTalk, camera }).catch((e) => console.error(`limpeza: ${e.message}`));
  }
  await browser.close();
}
