// CI: espera a lista de conversas aparecer na página da conta (DevTools do WebView2, INBOX_DEVTOOLS_PORT=9222)
// e imprime a hora em ms. Uso: node scripts/ci/abertura-lista.mjs [prazo em ms]
const wait = Number(process.argv[2] ?? 60000);
const limit = Date.now() + wait;
// Página travada não responde ao DevTools: sem isto a espera não terminaria.
setTimeout(() => {
  console.error("O DevTools parou de responder.");
  process.exit(1);
}, wait + 5000).unref();
const pause = (ms) => new Promise((ok) => setTimeout(ok, ms));
let page;
while (!page) {
  if (Date.now() > limit) throw new Error("A página da conta não apareceu no DevTools.");
  const targets = await fetch("http://127.0.0.1:9222/json").then((r) => r.json(), () => []);
  page = targets.find((t) => t.type === "page" && t.url.startsWith("http://127.0.0.1:"));
  if (!page) await pause(15);
}
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((ok, fail) => ((ws.onopen = ok), (ws.onerror = () => fail(new Error("Falha no WebSocket do DevTools.")))));
let id = 0;
const evaluate = (expression) =>
  new Promise((ok) => {
    const mine = ++id;
    ws.onmessage = (m) => {
      const data = JSON.parse(m.data);
      if (data.id === mine) ok(data.result?.result?.value);
    };
    ws.send(JSON.stringify({ id: mine, method: "Runtime.evaluate", params: { expression, returnByValue: true } }));
  });
while (!(await evaluate("document.querySelectorAll('.chat-row').length > 0"))) {
  if (Date.now() > limit) throw new Error(`A lista não apareceu. Tela: ${await evaluate("document.body?.innerText.slice(0, 300)")}`);
  await pause(15);
}
console.log(Date.now());
ws.close();
