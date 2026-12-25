// Conversas trancadas (T1, T2, T5 e T6) no servidor Rust com o seed fictício, WA_DISABLED=1 e SEM código definido.
// Uso: PLAYWRIGHT_CORE=<pasta do playwright-core> PORT=38306 node trancadas.mjs <saída>
// Deixa um código definido; destranca a conversa e remove a senha do app mesmo quando falha. Use uma pasta de dados descartável.
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_CORE ?? "playwright-core");
const out = process.argv[2] ?? ".verificacao/trancadas";
const base = `http://localhost:${process.env.PORT ?? 38291}`;
mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, locale: "pt-BR" });
const p = await ctx.newPage();
// Com o WhatsApp desligado a tela trava o campo de mensagem e "Nova conversa": aqui ela se vê conectada.
await p.addInitScript(() => {
  const parse = JSON.parse;
  const json = Response.prototype.json;
  const connected = (v) => {
    for (const x of [v, v?.connection]) if (x?.status === "desconectado") x.status = "conectado";
    return v;
  };
  JSON.parse = (...a) => connected(parse(...a));
  Response.prototype.json = async function () { return connected(await json.call(this)); };
});
const errors = [];
p.on("pageerror", (e) => errors.push(e.message));
/** Animações com fim terminadas (as que repetem não contam). */
const still = () => p.waitForFunction(() => document.getAnimations().every((a) => a.playState !== "running" || a.effect?.getComputedTiming().endTime === Infinity));
const shot = async (name) => (await still(), p.screenshot({ path: `${out}/trancadas-${name}.png` }));
const ok = (text) => console.log(`ok  ${text}`);
const api = (path, init) => p.evaluate(([u, i]) => fetch(u, i).then(async (r) => ({ status: r.status, text: await r.text() })), [path, init]);
const post = (path, body) => api(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
const [right, wrong] = [randomUUID(), randomUUID()];

const row = (name) => p.locator(".chat-item", { hasText: name });
const menu = async (name, item) => {
  await row(name).first().click({ button: "right" });
  await p.getByRole("menuitem", { name: item }).click();
};
const entry = p.getByRole("button", { name: "Trancadas", exact: true });
const folder = p.getByRole("complementary", { name: "Conversas trancadas" });
const code = p.getByLabel("Código", { exact: true });
const repeat = p.getByLabel("Repita o código");
const dialog = p.locator(".form-dialog");
const chats = async () => JSON.parse((await api("/api/chats")).text);
const countShown = () => p.getByRole("tab", { name: /Todas/ }).getAttribute("aria-label");
const search = async (text) => {
  const found = p.waitForResponse((r) => new URL(r.url()).pathname === "/api/search" && new URL(r.url()).searchParams.get("q") === text);
  await p.locator("#chat-search").fill(text);
  await found;
  await still();
};
/** Digita o código e envia quando a espera entre tentativas acabar. */
const type = async (text) => {
  await code.fill(text);
  await dialog.locator("button:enabled", { hasText: /^Abrir$/ }).waitFor();
  await code.press("Enter");
};
const enter = async () => {
  await entry.click();
  await type(right);
  await folder.waitFor();
  // Enquanto sai, o diálogo do código ainda engole o Esc.
  await dialog.waitFor({ state: "detached" });
};
const openLocked = async () => {
  await folder.locator(".chat-item", { hasText: "Mariana" }).click();
  await p.locator(".messages .bubble, .messages [data-id]").first().waitFor();
};
const back = p.getByRole("button", { name: "Trancar e voltar para as conversas" });
const toast = p.locator(".toast");
const field = p.locator(".composer__field textarea");
const stored = () => p.evaluate((key) => localStorage.getItem(key), `inbox:draft:${jid}`);
/** Trancada por outra página com a busca aberta aqui: o resultado sai sem mudar o texto. */
const searchWhileLocking = async () => {
  const lock = (locked) => post(`/api/chats/${encodeURIComponent(jid)}/lock`, { locked });
  await post("/api/locked/open", { code: right });
  await lock(false);
  await post("/api/locked/close", {});
  await row("Mariana").first().waitFor();
  await search("LA3420");
  const hit = p.locator(".list-pane__scroll", { hasText: "Voo LA3420" });
  await hit.waitFor();
  await lock(true);
  await hit.waitFor({ state: "detached" });
  assert.equal(await p.getByText(/\d+ mensage[mn]s? com/).count(), 0, "a contagem da busca ficou");
  await p.locator("#chat-search").fill("");
};
/** Nem a tela nem a API entregam a trancada. */
const gone = async () => {
  await row("Mariana").first().waitFor({ state: "detached" });
  await still();
  assert.ok(!(await p.locator("body").innerText()).includes("Mariana"), "o nome ficou na tela");
  assert.ok(!(await chats()).some((c) => c.name.includes("Mariana")));
  for (const path of ["chats", "media"]) {
    const res = await api(`/api/${path}/${encodeURIComponent(jid)}/${path === "chats" ? "messages" : "x"}`);
    assert.deepEqual([res.status, JSON.parse(res.text).error], [404, "Conversa não encontrada."]);
  }
};

let jid;
const password = randomUUID();
/** Mesmo com falha no meio, a pasta de dados fica sem trancada e sem senha. */
const restore = async () => {
  await post("/api/lock/unlock", { password });
  await post("/api/lock/remove", { current: password });
  if (!jid) return;
  for (;;) {
    const res = await post("/api/locked/open", { code: right });
    if (res.status !== 429) break;
    await p.waitForTimeout(JSON.parse(res.text).retryAfterMs);
  }
  await post(`/api/chats/${encodeURIComponent(jid)}/lock`, { locked: false });
  await post("/api/locked/close", {});
};

const run = async () => {
  await p.goto(base);
  await row("Mariana").first().waitFor();
  const before = await chats();
  jid = before.find((c) => c.name.includes("Mariana")).jid;
  const total = await countShown();
  await search("LA3420");
  await p.getByText("LA3420").first().waitFor();
  await p.locator("#chat-search").fill("");
  assert.equal(await entry.count(), 0, "sem código nem trancada, a entrada não aparece");

  // T1
  await row("Mariana").first().click();
  await p.locator(".messages").waitFor();
  await field.fill("rascunho reservado");
  await p.waitForFunction((key) => localStorage.getItem(key), `inbox:draft:${jid}`);
  await menu("Mariana", "Trancar conversa");
  await dialog.waitFor();
  await p.getByRole("button", { name: "Cancelar" }).click();
  await dialog.waitFor({ state: "detached" });
  assert.equal((await chats()).length, before.length);
  assert.equal(JSON.parse((await api("/api/locked")).text).defined, false);
  ok("cancelar o diálogo do código não muda nada");
  await menu("Mariana", "Trancar conversa");
  await code.fill(right.slice(0, 5));
  await repeat.fill(right.slice(0, 5));
  await p.getByRole("button", { name: "Definir código" }).click();
  await p.getByText("Use pelo menos 6 caracteres.").waitFor();
  await code.fill(right);
  await repeat.fill(wrong);
  await p.getByRole("button", { name: "Definir código" }).click();
  await p.getByText("Os códigos não são iguais.").waitFor();
  await shot("definir-codigo");
  await p.setViewportSize({ width: 375, height: 700 });
  await shot("definir-codigo-375");
  await p.setViewportSize({ width: 1280, height: 800 });
  await repeat.fill(right);
  await p.keyboard.press("Enter");
  await dialog.waitFor({ state: "detached" });
  await p.getByText("Escolha uma conversa").waitFor();
  await gone();
  assert.equal(await stored(), null, "o rascunho ficou no disco");
  assert.notEqual(await countShown(), total);
  await search("Mariana");
  assert.equal(await row("Mariana").count(), 0);
  await search("LA3420");
  assert.ok(!(await p.locator(".list-pane__scroll").innerText()).includes("Voo LA3420"), "a busca nas mensagens achou a trancada");
  await p.locator("#chat-search").fill("");
  await searchWhileLocking();
  await entry.waitFor();
  await toast.waitFor({ state: "detached" });
  await shot("entrada");
  await p.setViewportSize({ width: 375, height: 700 });
  await shot("entrada-375");
  await p.setViewportSize({ width: 1280, height: 800 });
  ok("T1: trancar pelo menu tira a conversa aberta da tela, da lista, da busca e da contagem");

  // O servidor só confere número com o WhatsApp conectado: aqui o pedido vai com o jid que ele acharia.
  await p.route("**/api/open-chat", (route) => route.continue({ postData: JSON.stringify({ jid }) }));
  await p.getByRole("button", { name: "Nova conversa", exact: true }).click();
  const contacts = p.getByRole("complementary", { name: "Nova conversa" });
  await contacts.locator("input").fill(`+${jid.split("@")[0]}`);
  await contacts.locator("button", { hasText: /\d{4}/ }).first().click();
  await p.getByText("Este número não tem WhatsApp. Confira o DDD e os dígitos.").waitFor();
  await p.unroute("**/api/open-chat");
  await gone();
  await toast.getByRole("button").last().click();
  await toast.waitFor({ state: "detached" });
  if (await contacts.count()) await p.keyboard.press("Escape");
  await contacts.waitFor({ state: "detached" });
  ok("Nova conversa com o número da trancada responde como número sem WhatsApp");

  // T6
  await entry.click();
  await type(wrong);
  await p.getByText("Código incorreto.").waitFor();
  await p.getByRole("button", { name: /Tente de novo em/ }).waitFor();
  assert.equal((await post("/api/locked/open", { code: right })).status, 429, "a espera vale também para a API");
  await type(wrong);
  await p.getByRole("button", { name: /Tente de novo em 2 s/ }).waitFor();
  await type(wrong);
  await p.getByRole("button", { name: /Tente de novo em [34] s/ }).waitFor();
  await shot("codigo-errado");
  await p.setViewportSize({ width: 375, height: 700 });
  await shot("codigo-errado-375");
  await p.setViewportSize({ width: 1280, height: 800 });
  await gone();
  await p.keyboard.press("Escape");
  await dialog.waitFor({ state: "detached" });
  ok("T6: código errado dá erro e espera crescente; a API não entrega a conversa");

  // T2. A pasta só aparece com a lista pronta, sem dizer antes que está vazia.
  let early;
  await p.route("**/api/locked/chats", async (route) => {
    await p.waitForTimeout(400);
    early = await folder.count();
    await route.continue();
  }, { times: 1 });
  // A chamada em curso de uma trancada ganha de volta o nome e o vídeo: abrir a pasta relê a chamada.
  let callReads = 0;
  const countCalls = (r) => void (new URL(r.url()).pathname === "/api/calls" && callReads++);
  p.on("request", countCalls);
  await enter();
  assert.equal(early, 0, "a pasta apareceu antes da lista");
  await folder.waitFor();
  for (let i = 0; i < 30 && !callReads; i++) await p.waitForTimeout(100);
  p.off("request", countCalls);
  assert.ok(callReads > 0, "abrir a pasta não releu a chamada");
  assert.equal(await p.getByText("Nenhuma conversa trancada").count(), 0);
  await openLocked();
  assert.equal(await field.inputValue(), "rascunho reservado", "o rascunho vale enquanto o app está aberto");
  assert.equal(await p.getByRole("button", { name: /Sugerir resposta|Ativar a IA|Revisar texto/ }).count(), 0, "IA na trancada");
  assert.ok(!(await chats()).some((c) => c.jid === jid), "a lista geral continua sem ela com a pasta aberta");
  await shot("pasta");
  await p.setViewportSize({ width: 375, height: 700 });
  await p.getByRole("button", { name: "Voltar para a lista" }).click();
  assert.ok(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await shot("pasta-375");
  await p.setViewportSize({ width: 1280, height: 800 });
  await folder.locator(".chat-item", { hasText: "Mariana" }).click();
  await p.locator(".messages").waitFor();
  await field.fill("outro rascunho reservado");
  await back.click();
  await folder.waitFor({ state: "detached" });
  assert.equal(await stored(), null, "o rascunho da trancada foi para o disco");
  await p.getByText("Escolha uma conversa").waitFor();
  await gone();
  ok("T2: o código certo abre a pasta e a conversa; sair tranca e fecha a conversa");

  // Avisos com o nome não sobram na tela depois de sair.
  await enter();
  await openLocked();
  const archive = async () => {
    await p.keyboard.press("Control+e");
    await toast.filter({ hasText: "Mariana" }).waitFor();
  };
  await archive();
  await back.click();
  await folder.waitFor({ state: "detached" });
  await toast.waitFor({ state: "detached" });
  await gone();
  await enter();
  await openLocked();
  await archive();
  ok("arquivar dentro da pasta avisa, e o aviso sai junto com ela");

  // Esc com o foco solto é da conversa aberta; sem conversa, ou com o foco na pasta, fecha a pasta.
  await p.locator(".messages .bubble, .messages [data-id]").first().click({ button: "right" });
  await p.getByRole("menuitem", { name: "Selecionar mensagens" }).click();
  await p.getByRole("checkbox", { name: "Desmarcar mensagem" }).first().waitFor();
  await p.evaluate(() => document.activeElement?.blur());
  await p.keyboard.press("Escape");
  await p.getByRole("checkbox", { name: "Desmarcar mensagem" }).first().waitFor({ state: "detached" });
  await still();
  assert.equal(await folder.count(), 1, "o Esc da seleção fechou a pasta");

  // O servidor não confirma: a tela sai da pasta na hora, avisa e insiste sozinha; esgotadas as tentativas, oferece outra.
  const left = async () => {
    await folder.waitFor({ state: "detached" });
    await row("Mariana").first().waitFor({ state: "detached" });
    await still();
    const html = await p.content();
    for (const text of ["Mariana", "outro rascunho reservado"]) assert.ok(!html.includes(text), `${text} ficou na tela`);
  };
  const isOpen = async () => JSON.parse((await api("/api/locked")).text).open;
  await p.route("**/api/locked/close", (route) => route.abort(), { times: 1 });
  await back.click();
  await p.getByText("Tentando de novo…").waitFor();
  await left();
  await toast.waitFor({ state: "detached" });
  assert.equal(await isOpen(), false, "a segunda tentativa não fechou a pasta");
  await gone();
  await enter();
  await openLocked();
  let tries = 0;
  await p.route("**/api/locked/close", (route) => (tries++, route.abort()));
  await back.click();
  await left();
  const again = toast.getByRole("button", { name: "Tentar de novo" });
  await again.waitFor();
  assert.equal(tries, 4);
  assert.equal(await isOpen(), true);
  await p.unroute("**/api/locked/close");
  await again.click();
  await toast.waitFor({ state: "detached" });
  await p.waitForFunction(() => fetch("/api/locked").then((r) => r.json()).then((s) => !s.open));
  await gone();
  ok("sem a confirmação do servidor a tela sai da pasta assim mesmo, avisa e tenta de novo");

  await enter();
  await folder.getByRole("button").first().focus();
  await p.keyboard.press("Escape");
  await folder.waitFor({ state: "detached" });
  await gone();
  assert.ok(await entry.evaluate((el) => el === document.activeElement), "o foco não voltou para Trancadas");
  await enter();
  await p.keyboard.press("Control+k");
  await folder.waitFor({ state: "detached" });
  await gone();
  await enter();
  await folder.locator(".chat-item", { hasText: "Mariana" }).click();
  await p.locator(".messages").waitFor();
  await p.reload();
  await row("Carlos").first().waitFor();
  await gone();
  ok("Esc, Ctrl+K e recarregar a página também trancam");

  await post("/api/lock/password", { password, current: "" });
  await enter();
  await folder.locator(".chat-item", { hasText: "Mariana" }).click();
  await p.locator(".messages").waitFor();
  await p.keyboard.press("Control+Shift+L");
  await p.getByRole("heading", { name: "WhatsApp Inbox bloqueado" }).waitFor();
  assert.equal((await api(`/api/chats/${encodeURIComponent(jid)}/messages`)).status, 404);
  await p.getByLabel("Senha").fill(password);
  await p.keyboard.press("Enter");
  await row("Carlos").first().waitFor();
  await gone();
  await post("/api/lock/remove", { current: password });
  ok("bloquear o app fecha a pasta; desbloquear volta com ela fechada");

  // T5
  await enter();
  await menu("Mariana", "Destrancar conversa");
  await p.getByText("Nenhuma conversa trancada").waitFor();
  await shot("pasta-vazia");
  await back.click();
  await row("Mariana").first().waitFor();
  await search("Mariana");
  await row("Mariana").first().waitFor();
  await p.locator("#chat-search").fill("");
  assert.equal((await chats()).length, before.length);
  ok("T5: destrancar devolve a conversa à lista e à busca");
  await p.waitForFunction((t) => [...document.querySelectorAll("[role=tab]")].some((x) => x.getAttribute("aria-label") === t), total);
  assert.deepEqual(errors, []);
};

try {
  await run();
} finally {
  await restore().catch((e) => console.error("não deu para limpar:", e.message));
  await browser.close();
}
console.log("Tudo certo.");
