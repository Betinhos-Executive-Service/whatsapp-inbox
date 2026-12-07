// CI (Windows): avalia uma expressão JS na página da conta do app Tauri pelo DevTools do WebView2.
// O app precisa ter sido aberto com INBOX_DEVTOOLS_PORT=9222.
// Uso: node scripts/ci/webview-eval.mjs "<expressão>"  → imprime o valor (JSON).
const expression = process.argv[2];
const targets = await (await fetch("http://127.0.0.1:9222/json")).json();
const page = targets.find((t) => t.type === "page" && t.url.startsWith("http://127.0.0.1:"));
if (!page) throw new Error(`Página da conta não encontrada: ${targets.map((t) => t.url).join(", ")}`);
const ws = new WebSocket(page.webSocketDebuggerUrl);
const timeout = (ms, what) => new Promise((_, fail) => setTimeout(() => fail(new Error(`Tempo esgotado: ${what}`)), ms).unref());
await Promise.race([
  new Promise((ok, fail) => {
    ws.onopen = ok;
    ws.onerror = () => fail(new Error("Falha ao abrir o WebSocket do DevTools."));
  }),
  timeout(15000, "abrir o WebSocket"),
]);
ws.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression, returnByValue: true, awaitPromise: true } }));
const reply = await Promise.race([
  new Promise((ok, fail) => {
    ws.onmessage = (m) => {
      const data = JSON.parse(m.data);
      if (data.id === 1) ok(data);
    };
    ws.onclose = () => fail(new Error("O DevTools fechou a conexão sem responder."));
  }),
  timeout(30000, "resposta do DevTools"),
]);
ws.close();
if (reply.result?.exceptionDetails) throw new Error(JSON.stringify(reply.result.exceptionDetails));
console.log(JSON.stringify(reply.result?.result?.value ?? null));
