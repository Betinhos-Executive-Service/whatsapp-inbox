// Bloqueio do app (B1, B2, B3 e B5) no servidor Rust com o seed fictício, WA_DISABLED=1 e SEM senha definida.
// Uso: PLAYWRIGHT_CORE=<pasta do playwright-core> PORT=38303 node bloqueio.mjs <saída>
// Termina removendo a senha. Use uma pasta de dados descartável.
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT_CORE ?? "playwright-core");
const out = process.argv[2] ?? ".verificacao/bloqueio";
const base = `http://localhost:${process.env.PORT ?? 38291}`;
mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
const ctx = await browser.newContext({ viewport: { width: 1280, height: 800 }, locale: "pt-BR" });
const p = await ctx.newPage();
const errors = [];
p.on("pageerror", (e) => errors.push(e.message));
// 500 ms: deixa terminar o fade das seções e do modal.
const shot = async (name) => (await p.waitForTimeout(500), p.screenshot({ path: `${out}/bloqueio-${name}.png` }));
const ok = (text) => console.log(`ok  ${text}`);
const heading = p.getByRole("heading", { name: "WhatsApp Inbox bloqueado" });
const api = (path, init) => p.evaluate(([u, i]) => fetch(u, i).then(async (r) => ({ status: r.status, text: await r.text() })), [path, init]);
const post = (path, body) => api(path, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
const settings = async () => {
  await p.getByRole("button", { name: "Configurações" }).first().click();
  await p.getByRole("tab", { name: "Bloqueio do app" }).click();
};
const onlyLock = async () => {
  await heading.waitFor();
  assert.equal(await p.locator(".app, .chat-item, .rail, dialog").count(), 0, "sobrou app atrás do bloqueio");
  assert.ok(!(await p.locator("body").innerText()).includes("Mariana"));
};
const unlock = async (password) => {
  await p.getByLabel("Senha").fill(password);
  await p.keyboard.press("Enter");
};

await p.goto(base);
await p.locator(".chat-item").first().waitFor();
await p.keyboard.press("Control+Shift+L");
await p.waitForTimeout(300);
assert.equal(await heading.count(), 0);
ok("sem senha: Ctrl+Shift+L não faz nada");

await settings();
await p.getByText("Não há recuperação de senha").waitFor();
await shot("config-sem-senha");
const [senha, repete] = [p.getByLabel("Senha", { exact: true }), p.getByLabel("Repita a senha")];
await senha.fill("12345");
await repete.fill("12345");
await p.getByRole("button", { name: "Ativar bloqueio" }).click();
await p.getByText("Use pelo menos 6 caracteres.").waitFor();
await senha.fill("segredo1");
await repete.fill("segredo2");
await p.getByRole("button", { name: "Ativar bloqueio" }).click();
await p.getByText("As senhas não são iguais.").waitFor();
await repete.fill("segredo1");
await p.getByRole("button", { name: "Ativar bloqueio" }).click();
await p.getByRole("button", { name: "Bloquear agora" }).waitFor();
await shot("config-com-senha");
await p.getByRole("button", { name: "Trocar senha" }).click();
await p.getByLabel("Senha atual").fill("errada99");
await p.getByLabel("Senha nova").fill("segredo3");
await repete.fill("segredo3");
await p.getByRole("button", { name: "Trocar senha" }).click();
await p.getByText(/Senha incorreta\. Tente de novo em 1 s/).waitFor();
await shot("trocar-senha-errada");
await p.waitForTimeout(1100);
await p.getByLabel("Senha atual").fill("segredo1");
await p.getByRole("button", { name: "Trocar senha" }).click();
await p.getByRole("button", { name: "Bloquear agora" }).waitFor();
ok("B5: definir, erros de senha curta e diferente, trocar pede a atual");
await p.keyboard.press("Escape");

await p.locator(".chat-item", { hasText: "Mariana" }).first().click();
await p.locator(".messages").waitFor();
const other = await ctx.newPage();
await other.goto(base);
await other.locator(".chat-item").first().waitFor();
await p.bringToFront();
await p.keyboard.press("Control+Shift+L");
await onlyLock();
await shot("tela");
await other.getByRole("heading", { name: "WhatsApp Inbox bloqueado" }).waitFor();
ok("B1: Ctrl+Shift+L mostra só a tela de bloqueio, também na outra janela");
assert.equal((await api("/api/chats")).status, 200);
ok("bloqueado, a API do MCP responde");

await unlock("errada99");
await p.getByText("Senha incorreta.").waitFor();
await p.getByRole("button", { name: /Tente de novo em/ }).waitFor();
assert.equal((await post("/api/lock/unlock", { password: "segredo3" })).status, 429);
await p.waitForTimeout(1100);
await unlock("errada98");
await p.getByRole("button", { name: /Tente de novo em 2 s/ }).waitFor();
await p.waitForTimeout(2100);
await unlock("errada97");
await p.getByRole("button", { name: /Tente de novo em [34] s/ }).waitFor();
await shot("senha-errada");
await p.reload();
await onlyLock();
await p.getByRole("button", { name: /Tente de novo em/ }).waitFor();
ok("B2: errada mostra erro e espera crescente; recarregar continua bloqueado e esperando");
await p.waitForTimeout(4100);
await unlock("segredo3");
await p.locator(".chat-item", { hasText: "Mariana" }).first().click();
await p.locator(".messages").waitFor();
await p.keyboard.press("Control+Shift+L");
await onlyLock();
await unlock("segredo3");
await p.locator(".messages").waitFor();
ok("B2: a certa volta para a conversa aberta");

if (!process.env.SEM_ESPERA) {
  await other.close();
  await post("/api/lock/auto", { minutes: 1 });
  await p.reload();
  await p.locator(".chat-item").first().waitFor();
  const start = Date.now();
  while (Date.now() - start < 70_000) {
    await p.mouse.move(300 + ((Date.now() / 1000) % 50), 300);
    await p.waitForTimeout(2000);
  }
  assert.equal(await heading.count(), 0, "bloqueou com a pessoa usando");
  const idle = Date.now();
  await heading.waitFor({ timeout: 80_000 });
  ok(`B3: usando por 70 s não bloqueia; parado bloqueia em ${Math.round((Date.now() - idle) / 1000)} s (1 min + até 5 s)`);
} else {
  // Sem conversa aberta, como no caminho completo: em 375 px ela cobriria a lista.
  await p.reload();
  await p.locator(".chat-item").first().waitFor();
  await p.keyboard.press("Control+Shift+L");
  await heading.waitFor();
}

assert.equal(await p.locator(".lock button").count(), 1, "a tela de bloqueio só tem o Desbloquear");
await p.setViewportSize({ width: 375, height: 700 });
assert.ok(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
await shot("tela-375");
await unlock("segredo3");
await p.locator(".chat-item").first().waitFor();
await settings();
await p.getByText("Não há recuperação de senha").waitFor();
await shot("config-com-senha-375");
await p.setViewportSize({ width: 1280, height: 800 });
await p.getByRole("button", { name: "Remover senha" }).click();
await p.getByLabel("Senha atual").fill("segredo3");
await p.getByRole("button", { name: "Remover senha" }).click();
await p.getByRole("button", { name: "Ativar bloqueio" }).waitFor();
assert.equal(JSON.parse((await api("/api/lock")).text).enabled, false);
ok("B5: remover pede a senha atual e tira o bloqueio");
assert.deepEqual(errors, []);
await browser.close();
console.log("Tudo certo.");
