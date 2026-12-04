// Popup animado da atualização (desktop/splash/index.html), no padrão do RenanDock.
//
// 1. Ao instalar uma versão: o app mostra o popup enquanto encerra as contas. No Windows, antes
//    de fechar, passa a vez ao installer/splash.ps1 (num powershell.exe à parte, fora do taskkill
//    do instalador), que mostra a mesma cena em GIF enquanto o instalador roda em silêncio.
// 2. Na primeira abertura da versão nova: "Atualizado para vX" por 2 s e o sinal "pronto", que
//    fecha o popup do instalador.
import { app, BrowserWindow, screen } from "electron";
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const W = 440;
const H = 264;
/** Sinais trocados com o installer/splash.ps1 (mesma pasta que o customInit do installer.nsh usa). */
export const SIGNALS = join(tmpdir(), "whatsapp-inbox-splash");

function open(query: Record<string, string>) {
  const { workArea } = screen.getPrimaryDisplay();
  const win = new BrowserWindow({
    width: W,
    height: H,
    x: Math.round(workArea.x + (workArea.width - W) / 2),
    y: Math.round(workArea.y + (workArea.height - H) / 2),
    frame: false,
    transparent: true,
    resizable: false,
    minimizable: false,
    maximizable: false,
    fullscreenable: false,
    skipTaskbar: true,
    alwaysOnTop: true,
    hasShadow: false,
    show: false,
    title: "WhatsApp Inbox",
    webPreferences: { contextIsolation: true, sandbox: true, nodeIntegration: false },
  });
  win.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
  win.webContents.on("will-navigate", (event) => event.preventDefault());
  win.once("ready-to-show", () => win.showInactive());
  void win.loadFile(join(app.getAppPath(), "dist", "splash", "index.html"), { query }).catch(() => undefined);
  return win;
}

/** Popup "Atualizando" enquanto o app se prepara para instalar. */
export function showUpdating() {
  try {
    return open({ modo: "atualizando" });
  } catch {
    return null; // o popup é cortesia: nunca impede a atualização
  }
}

/**
 * Windows: inicia o popup do instalador e espera ele aparecer (até 6 s), para a troca de janelas
 * não deixar a tela vazia. Devolve se apareceu; se não, o instalador mostra a própria janela.
 */
export async function handOffToInstaller(log: (message: string) => void): Promise<boolean> {
  if (process.platform !== "win32" || !app.isPackaged) return false;
  const script = join(process.resourcesPath, "splash", "splash.ps1");
  const shown = join(SIGNALS, "exibindo");
  try {
    if (!existsSync(script)) throw new Error(`${script} não existe.`);
    mkdirSync(SIGNALS, { recursive: true });
    rmSync(shown, { force: true });
    // Dois saltos, medidos no Windows em 04/12/2026:
    // - spawn com detached vira DETACHED_PROCESS (sem console) e o powershell.exe sai em ~0,1 s,
    //   código 0, sem rodar o script;
    // - sem detached, o filho entra no job do Node, que o encerra quando o app fecha para instalar.
    // Então um powershell comum (com console oculto) só lança o popup por Start-Process, que cria
    // o neto fora do job do Node, e sai.
    // Literal do PowerShell; no -ArgumentList vai entre aspas duplas, que o Start-Process não põe.
    const literal = (value: string) => `'${value.replace(/'/g, "''")}'`;
    const argument = (value: string) => literal(`"${value}"`);
    const launcher = [
      `Start-Process -FilePath 'powershell.exe' -WindowStyle Hidden -WorkingDirectory ${literal(SIGNALS)}`,
      "-ArgumentList '-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-WindowStyle','Hidden','-File',",
      `${argument(script)},'-Pasta',${argument(SIGNALS)}`,
    ].join(" ");
    const child = spawn(
      "powershell.exe",
      ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", Buffer.from(launcher, "utf16le").toString("base64")],
      { cwd: SIGNALS, windowsHide: true, stdio: "ignore" },
    );
    child.on("error", (error) => log(`Popup do instalador não iniciou: ${error.message}`));
    child.on("exit", (code) => {
      if (code !== 0) log(`Lançador do popup do instalador saiu com código ${code}.`);
    });
    child.unref();
  } catch (error) {
    log(`Popup do instalador não iniciou: ${error instanceof Error ? error.message : String(error)}`);
    return false;
  }
  for (let waited = 0; waited < 6000; waited += 100) {
    if (existsSync(shown)) return true;
    await new Promise((r) => setTimeout(r, 100));
  }
  log("Popup do instalador não apareceu em 6 s.");
  return false;
}

/**
 * Na abertura: avisa o popup do instalador que o app abriu e, se a versão mudou desde a última
 * abertura, mostra "Atualizado para vX". Não aparece ao iniciar escondido (com o Windows).
 */
export function afterStart(options: { userData: string; hidden: boolean }) {
  const current = app.getVersion();
  const file = join(options.userData, "versao-aberta.txt");
  let previous: string | null = null;
  try {
    previous = readFileSync(file, "utf8").trim() || null;
  } catch {
    // primeira abertura (ou arquivo apagado): nada a anunciar
  }
  try {
    writeFileSync(file, current);
  } catch {
    // sem gravar, só repete o aviso na próxima abertura
  }
  const signalReady = () => {
    try {
      mkdirSync(SIGNALS, { recursive: true });
      writeFileSync(join(SIGNALS, "pronto"), new Date().toISOString());
    } catch {
      // o popup do instalador some sozinho em 2 minutos
    }
  };
  if (!app.isPackaged || options.hidden || !previous || previous === current) return signalReady();
  const win = open({ modo: "atualizado", versao: current });
  // O popup novo cobre o do instalador antes de ele sumir: a troca não pisca.
  win.once("show", signalReady);
  setTimeout(signalReady, 3000);
  setTimeout(() => {
    if (!win.isDestroyed()) win.close();
  }, 2600);
}

