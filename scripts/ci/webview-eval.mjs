// CI (Windows): avalia uma expressão JS na página da conta do app Tauri pelo DevTools do WebView2.
// O app precisa ter sido aberto com WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222.
// Uso: node scripts/ci/webview-eval.mjs "<expressão>"  → imprime o valor (JSON).
const expression = process.argv[2];
// CDP_PORT: controle no Edge do runner (página about:blank); sem ele, o app na 9222.
const port = process.env.CDP_PORT ?? "9222";
const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
const page = targets.find((t) => t.type === "page" && (process.env.CDP_PORT || t.url.startsWith("http://127.0.0.1:")));
if (!page) throw new Error(`Página da conta não encontrada: ${targets.map((t) => t.url).join(", ")}`);
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((ok, fail) => {
  ws.onopen = ok;
  ws.onerror = fail;
});
ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression, returnByValue: true, awaitPromise: true } }));
const reply = await new Promise((ok) => {
  ws.onmessage = (m) => ok(JSON.parse(m.data));
});
ws.close();
if (reply.result?.exceptionDetails) throw new Error(JSON.stringify(reply.result.exceptionDetails));
console.log(JSON.stringify(reply.result?.result?.value ?? null));
