// Teste da câmera em Configurações → Chamadas (fatia 3 do vídeo), contra o servidor Rust de verdade com a
// câmera de mentira: rotas, preferência, prévia, prazo e bloqueio são os dele. Sobe e encerra o servidor.
// Uso: cargo build -p inbox-server --example camera_falsa; pnpm build; node seed.ts <dados>
//   PLAYWRIGHT_CORE=<pasta do playwright-core> CAMERA_BIN=$CARGO_TARGET_DIR/debug/examples/camera_falsa \
//   PORT=38310 DATA_DIR=<dados> node camera.mjs <saída>
// Devolve no fim as preferências que mudou e remove a senha do bloqueio. Use uma pasta de dados descartável.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_CORE ?? "playwright-core");
const out = process.argv[2] ?? ".verificacao/camera";
const port = process.env.PORT ?? "38310";
const base = `http://localhost:${port}`;
// Folga para o cenário 6: a segunda prévia espera a vez 5 s antes de ser recusada.
const LIMIT = 30;
const SENHA = "camera-teste-1";
const { CAMERA_BIN, DATA_DIR } = process.env;
assert.ok(CAMERA_BIN && DATA_DIR, "defina CAMERA_BIN e DATA_DIR");
mkdirSync(out, { recursive: true });
const ok = (text) => console.log(`ok  ${text}`);

const server = spawn(CAMERA_BIN, {
  env: { ...process.env, PORT: port, INBOX_ROOT: process.cwd(), DIST_DIR: `${process.cwd()}/dist`, WA_DISABLED: "1", INBOX_CAMERA_LIMIT: String(LIMIT), INBOX_MCP_FILE: `${DATA_DIR}/mcp.json` },
  stdio: ["ignore", "pipe", "inherit"],
});
await new Promise((done, fail) => {
  server.stdout.on("data", (text) => String(text).includes("WhatsApp Inbox em") && done());
  server.on("exit", (code) => fail(new Error(`o servidor saiu com ${code} (porta ${port} ocupada?)`)));
});

const browser = await chromium.launch();
const errors = [];

async function open({ viewport = { width: 1280, height: 800 } } = {}) {
  const context = await browser.newContext({ viewport, locale: "pt-BR" });
  const page = await context.newPage();
  page.on("pageerror", (e) => errors.push(e.message));
  page.previews = [];
  page.on("websocket", (ws) => ws.url().includes("/api/calls/camera") && page.previews.push(ws));
  await page.addInitScript(() => {
    const real = HTMLCanvasElement.prototype.getContext;
    // Para ler o canvas depois de desenhado.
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
  // O WhatsApp está desligado: a tela precisa se achar conectada para mostrar as conversas.
  await page.route(/\/api\/(state|settings)$/, async (r) => {
    const res = await r.fetch({ maxRetries: 2 });
    const json = await res.json();
    json.connection.status = "conectado";
    await r.fulfill({ response: res, json });
  });
  await page.goto(base);
  await page.locator(".chat-item").first().waitFor();
  return page;
}

const prefs = (page, patch) =>
  page.evaluate(async (p) => {
    const res = await fetch("/api/settings", { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ prefs: p }) });
    if (!res.ok) throw new Error(await res.text());
    const state = await res.json();
    state.connection.status = "conectado";
    window.__sse.state(state);
  }, patch);
const saved = (page) => page.evaluate(() => fetch("/api/state").then((r) => r.json()).then((s) => s.prefs));
const dialog = (page) => page.getByRole("dialog", { name: "Configurações" });
const openCalls = async (page) => {
  await page.getByRole("button", { name: "Configurações" }).first().click();
  await page.getByRole("tab", { name: "Chamadas" }).click();
};
const close = async (page) => {
  await page.getByRole("button", { name: "Fechar configurações" }).click();
  // Com a escolha trocada e não salva, a tela pergunta antes.
  const discard = page.getByRole("button", { name: "Descartar" });
  await discard.waitFor({ timeout: 500 }).then(() => discard.click(), () => undefined);
  await dialog(page).waitFor({ state: "detached" });
};
const select = (page) => dialog(page).getByRole("combobox", { name: "Câmera", exact: true });
const pick = async (page, name) => {
  await select(page).click();
  await page.getByRole("option", { name }).click();
};
const test = (page) => dialog(page).getByRole("button", { name: "Testar câmera" });
const stop = (page) => dialog(page).getByRole("button", { name: "Parar" });
const preview = (page) => page.locator(".camera-test");

/** O número desenhado em blocos no quadro que está no canvas (o servidor reduz à largura da prévia). */
const number = (page) =>
  page.evaluate(() => {
    const canvas = document.querySelector(".camera-test__canvas");
    const copy = document.createElement("canvas");
    copy.width = canvas.width;
    copy.height = canvas.height;
    const context = copy.getContext("2d");
    context.drawImage(canvas, 0, 0);
    let n = 0;
    for (let bit = 0; bit < 16; bit++) if (context.getImageData(((bit % 8) * 16 + 8) * (canvas.width / 640), ((bit >> 3) * 16 + 8) * (canvas.height / 480), 1, 1).data[1] > 128) n |= 1 << bit;
    return { n, width: canvas.width, height: canvas.height };
  });
async function start(page) {
  await test(page).click();
  await preview(page).getByText("Câmera ligada").waitFor();
  await preview(page).scrollIntoViewIfNeeded();
  return page.previews.at(-1);
}
const closed = async (ws) => ws.isClosed() || ws.waitForEvent("close", { timeout: 5000 });

/** Sem rolagem horizontal nem nada cortado no painel. */
async function tidy(page, where) {
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `rolagem horizontal: ${where}`);
  const bad = await page.locator("#settings-panel").evaluate((root) =>
    [root, ...root.querySelectorAll("*")].filter((el) => {
      const r = el.getBoundingClientRect();
      if (!r.width || el.closest("svg")) return false;
      const overflows = el === root && root.scrollWidth > root.clientWidth + 1;
      const clipped = el.matches("button, p, span, label, h3") && el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1;
      return overflows || clipped || r.right > innerWidth + 0.5;
    }).map((el) => el.outerHTML.slice(0, 90)));
  assert.deepEqual(bad, [], `texto cortado: ${where}`);
}
const shot = async (page, name) => {
  await page.evaluate(() => Promise.all(document.getAnimations().filter((a) => a.effect?.getTiming().iterations !== Infinity).map((a) => a.finished.catch(() => {}))));
  await page.screenshot({ path: `${out}/camera-${name}.png`, style: ".toasts { visibility: hidden }" });
};

let before = null;
const page = await open();
try {
  before = await saved(page);
  await prefs(page, { videoCalls: false, camera: null, theme: "light", uiStyle: "classic" });

  // 1. o seletor, com o vídeo ligado, e a escolha que fica
  await openCalls(page);
  assert.equal(await select(page).count(), 0, "com o vídeo desligado não há seletor");
  await page.getByRole("checkbox", { name: /Chamada de vídeo \(experimental\)/ }).check();
  await select(page).getByText("Webcam integrada").waitFor();
  await select(page).click();
  assert.deepEqual(await page.getByRole("option").allTextContents(), ["Webcam integrada", "Câmera USB HD", "Câmera em uso por outro programa"]);
  await shot(page, "lista");
  await page.getByRole("option", { name: "Câmera USB HD" }).click();
  await page.getByRole("button", { name: "Salvar alterações" }).click();
  await dialog(page).waitFor({ state: "detached" });
  assert.equal((await saved(page)).camera, "cam-b");
  await page.reload();
  await page.locator(".chat-item").first().waitFor();
  await openCalls(page);
  await select(page).getByText("Câmera USB HD").waitFor();
  assert.equal(page.previews.length, 0, "listar não liga a câmera");
  await shot(page, "seletor");
  ok("1: com o vídeo ligado aparecem as 3 câmeras do servidor; a escolha é salva e volta depois de recarregar");

  // 2. testar e parar
  let ws = await start(page);
  assert.ok(ws.url().endsWith("/api/calls/camera?id=cam-b"), ws.url());
  const first = await number(page);
  const wide = await preview(page).evaluate((el) => el.clientWidth);
  assert.deepEqual([first.width, first.height], [wide, Math.floor((480 * wide) / 640) & ~1], "quadro na largura da prévia, sem distorcer");
  assert.ok(first.n > 0);
  await page.waitForTimeout(300);
  const later = await number(page);
  assert.ok(later.n > first.n, `quadros ${first.n} → ${later.n}`);
  assert.equal(await page.locator(".camera-test__canvas").evaluate((c) => getComputedStyle(c).transform), "matrix(-1, 0, 0, 1, 0, 0)", "espelhada");
  await stop(page).waitFor();
  await shot(page, "previa-claro");
  await tidy(page, "1280 claro");
  await stop(page).click();
  await closed(ws);
  assert.equal(await preview(page).count(), 0);
  await test(page).waitFor();
  ok(`2: prévia espelhada com quadros numerados (${first.n} → ${later.n}), \"Câmera ligada\" e \"Parar\"; parar fecha e some`);

  // 6. uma prévia por vez, com a tela explicando a recusa
  ws = await start(page);
  const other = await open();
  await openCalls(other);
  await test(other).click();
  await dialog(other).getByRole("alert").getByText(/Há outra prévia ou uma chamada/).waitFor();
  assert.equal(await preview(other).count(), 0);
  await other.context().close();
  ok("6: com uma prévia aberta, a segunda é recusada com aviso");

  // 3. trocar de aba, fechar e bloquear soltam a câmera (só dá para abrir outra se soltou)
  await page.getByRole("tab", { name: "Geral" }).click();
  await closed(ws);
  await page.getByRole("tab", { name: "Chamadas" }).click();
  await test(page).waitFor();
  ws = await start(page);
  await close(page);
  await closed(ws);
  await openCalls(page);
  // Janela minimizada ou escondida: a prévia para e o botão volta a "Testar câmera".
  ws = await start(page);
  await page.evaluate(() => {
    Object.defineProperty(document, "hidden", { configurable: true, get: () => true });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await closed(ws);
  await test(page).waitFor();
  assert.equal(await preview(page).count(), 0);
  await page.evaluate(() => delete document.hidden);
  ws = await start(page);
  await pick(page, "Webcam integrada");
  await closed(ws);
  await test(page).waitFor();
  ws = await start(page);
  assert.equal(await page.evaluate((p) => fetch("/api/lock/password", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ password: p, current: "" }) }).then((r) => r.status), SENHA), 200);
  await page.reload();
  await page.locator(".chat-item").first().waitFor();
  await openCalls(page);
  ws = await start(page);
  await page.keyboard.press("Control+Shift+L");
  await page.getByRole("heading", { name: "WhatsApp Inbox bloqueado" }).waitFor();
  await closed(ws);
  assert.equal(await preview(page).count(), 0);
  await page.getByLabel("Senha").fill(SENHA);
  await page.keyboard.press("Enter");
  await page.locator(".chat-item").first().waitFor();
  ok("3: trocar de aba, fechar, trocar de câmera e bloquear fecham a conexão, e a seguinte abre (a câmera foi solta)");

  // 4. prazo
  if (!(await dialog(page).count())) await openCalls(page);
  else await page.getByRole("tab", { name: "Chamadas" }).click();
  const since = Date.now();
  ws = await start(page);
  await dialog(page).getByRole("alert").getByText("A prévia parou depois de 2 minutos.").waitFor({ timeout: (LIMIT + 10) * 1000 });
  await closed(ws);
  await test(page).waitFor();
  assert.equal(await preview(page).count(), 0);
  await test(page).scrollIntoViewIfNeeded();
  await shot(page, "prazo");
  ok(`4: o servidor fechou sozinho em ${Math.round((Date.now() - since) / 1000)} s (prazo do teste: ${LIMIT} s) e a tela voltou com o aviso`);

  // 5. câmera que não abre
  await pick(page, "Câmera em uso por outro programa");
  await test(page).click();
  await dialog(page).getByRole("alert").getByText(/Não foi possível abrir a câmera/).waitFor();
  await test(page).waitFor();
  assert.equal(await preview(page).count(), 0);
  await shot(page, "falha");
  await tidy(page, "falha");
  await pick(page, "Webcam integrada");
  await start(page);
  await stop(page).click();
  ok("5: câmera que não abre mostra o erro e nada fica preso: a outra abre em seguida");
  await close(page);

  // borda: a câmera salva sumiu
  await prefs(page, { camera: "cam-que-saiu" });
  await openCalls(page);
  await select(page).getByText("Webcam integrada").waitFor();
  await dialog(page).getByText("A câmera escolhida não foi encontrada. Usando a primeira.").waitFor();
  await select(page).scrollIntoViewIfNeeded();
  await shot(page, "sumiu");
  ws = await start(page);
  await close(page);
  ok("borda: a câmera salva que sumiu cai na primeira e a tela diz");

  // 5 (sem câmera) e servidor sem o recurso: só a lista é trocada na página
  await page.route("**/api/calls/cameras", (r) => r.fulfill({ json: { cameras: [] } }));
  await openCalls(page);
  await dialog(page).getByText("Nenhuma câmera encontrada").waitFor();
  assert.equal(await test(page).isDisabled(), true);
  await shot(page, "sem-camera");
  await close(page);
  await page.route("**/api/calls/cameras", (r) => r.fulfill({ status: 404, json: { error: "Rota não encontrada." } }));
  const answered = page.waitForResponse("**/api/calls/cameras");
  await openCalls(page);
  await answered;
  assert.equal(await dialog(page).getByText(/Testar câmera|Nenhuma câmera/).count(), 0);
  await close(page);
  await page.unroute("**/api/calls/cameras");
  ok("5: sem câmera, \"Nenhuma câmera encontrada\" e botão desabilitado; rota 404, sem seletor");

  // 8. larguras, temas e estilos, com a prévia aberta
  await prefs(page, { camera: "cam-a" });
  await openCalls(page);
  await start(page);
  for (const [width, height] of [[1280, 800], [1000, 700], [375, 700]]) {
    await page.setViewportSize({ width, height });
    for (const [theme, uiStyle, name] of [["light", "classic", "claro"], ["dark", "classic", "escuro"], ["light", "glass", "vidro-claro"], ["dark", "glass", "vidro-escuro"]]) {
      await prefs(page, { theme, uiStyle });
      // O prazo do teste é curto: a prévia pode ter vencido no meio.
      if (!(await preview(page).count())) await start(page);
      await preview(page).getByText("Câmera ligada").waitFor();
      await stop(page).scrollIntoViewIfNeeded();
      await preview(page).scrollIntoViewIfNeeded();
      await shot(page, `${width}-${name}`);
      await tidy(page, `${width} ${name}`);
    }
  }
  if (!(await preview(page).count())) await start(page);
  await select(page).focus();
  await page.keyboard.press("Tab");
  const focus = await page.evaluate(() => [document.activeElement.textContent.trim(), getComputedStyle(document.activeElement).boxShadow, getComputedStyle(document.activeElement).outlineStyle]);
  assert.equal(focus[0], "Parar");
  assert.ok(focus[1] !== "none" || focus[2] !== "none", "foco visível");
  await page.keyboard.press("Enter");
  await test(page).waitFor();
  ok("8: 1280, 1000 e 375 px, claro e escuro, Clássico e Vidro, sem rolagem horizontal nem texto cortado; teclado para a prévia");
  assert.deepEqual(errors, []);
  console.log("Tudo certo.");
} finally {
  const clean = await browser.newPage();
  await clean.goto(base).catch(() => undefined);
  await clean.evaluate(async ([old, senha]) => {
    const post = (path, body) => fetch(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
    await post("/api/lock/unlock", { password: senha });
    await post("/api/lock/remove", { current: senha });
    if (!old) return;
    const { videoCalls, camera, theme, uiStyle } = old;
    await fetch("/api/settings", { method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify({ prefs: { videoCalls, camera, theme, uiStyle } }) });
  }, [before, SENHA]).catch((e) => console.error(`limpeza: ${e.message}`));
  await browser.close();
  server.kill();
}
