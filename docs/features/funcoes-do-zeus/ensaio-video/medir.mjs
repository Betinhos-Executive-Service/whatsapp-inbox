// ENSAIO: roda a sondagem e as medidas. Uso: node medir.mjs <chromium|chromium-janela|webkit> <porta> [casos separados por vírgula]
import { spawn } from "node:child_process";
const [motor, porta, lista] = process.argv.slice(2);
const base = `http://127.0.0.1:${porta}`;
const casos = (lista ?? "sondagem,webgl:640:480:15,webgl:640:480:30,webgl:1280:720:25,vf:640:480:30,2d:640:480:30,2d:1280:720:25,h264:640:480:30").split(",");
const { chromium } = await import("/opt/node-tools/node_modules/playwright/index.mjs");
const nav = motor === "webkit" ? null : await chromium.launch({ headless: motor === "chromium", args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream"] });
for (const caso of casos) {
  const [modo, w, h, fps] = caso.split(":");
  const url = modo === "sondagem" ? `${base}/sondagem` : `${base}/?modo=${modo}&w=${w}&h=${h}&fps=${fps}`;
  const proximo = fetch(`${base}/proximo`, { signal: AbortSignal.timeout(45000) }).then((r) => r.text());
  await new Promise((r) => setTimeout(r, 200));
  let fechar;
  if (nav) {
    const p = await nav.newPage({ viewport: { width: 1300, height: 900 } });
    p.on("pageerror", (e) => console.log("  erro na página:", e.message));
    await p.goto(url);
    fechar = () => p.close();
  } else {
    const f = spawn(process.env.WEBKIT_HOST, [url, "45"], { stdio: ["ignore", "inherit", "ignore"] });
    fechar = () => f.kill(); // só o processo que este script abriu
  }
  console.log(`${motor} ${caso}: ${await proximo.catch((e) => "SEM RESULTADO " + e.message)}`);
  await fechar();
}
await nav?.close();
