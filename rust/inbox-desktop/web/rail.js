// Trilho de contas (porte de desktop/rail/rail.ts + rail-preload.ts): lista as contas, troca a conta
// ativa e desenha o selo da barra de tarefas. Fala com o app pelo comando `bridge`.
const call = (channel, args) => window.__TAURI_INTERNALS__.invoke("bridge", { channel, args: args ?? null });

const initials = (name) =>
  name.split(" ").filter(Boolean).slice(0, 2).map((w) => w[0].toUpperCase()).join("") || "?";
const STATUS_LABEL = { ok: "", wait: "", qr: "QR", error: "!" };

function render(accounts) {
  const list = document.getElementById("accounts");
  list.replaceChildren(
    ...accounts.map((a, i) => {
      const li = document.createElement("li");
      const button = document.createElement("button");
      button.type = "button";
      button.className = "account";
      button.textContent = initials(a.name);
      button.setAttribute("aria-current", String(a.active));
      const unread = a.unread > 0 ? `, ${a.unread} não lidas` : "";
      const shortcut = i < 9 ? ` (Ctrl+${i + 1})` : "";
      button.title = `${a.name} · ${a.statusText}${unread}${shortcut}`;
      button.setAttribute("aria-label", `${a.name}, ${a.statusText}${unread}`);
      button.addEventListener("click", () => call("rail:select", a.id));
      button.addEventListener("contextmenu", (e) => {
        e.preventDefault();
        call("rail:menu", a.id);
      });
      if (a.unread > 0) {
        const badge = document.createElement("span");
        badge.className = "account__unread";
        badge.textContent = a.unread > 99 ? "99+" : String(a.unread);
        badge.setAttribute("aria-hidden", "true");
        button.append(badge);
      }
      const status = document.createElement("span");
      status.className = `account__status account__status--${a.status}`;
      status.textContent = STATUS_LABEL[a.status];
      status.setAttribute("aria-hidden", "true");
      button.append(status);
      li.append(button);
      return li;
    }),
  );
}

// O app empurra o estado por aqui (eval), como o "rail:state" do Electron.
window.__railState = render;
document.getElementById("add").addEventListener("click", () => call("rail:add"));
addEventListener("keydown", (e) => {
  if (e.ctrlKey && !e.altKey && !e.shiftKey && /^[1-9]$/.test(e.key)) {
    e.preventDefault();
    call("shortcut", Number(e.key));
  }
}, true);

// Selo com o total de todas as contas (porte de ui/badge.ts): disco navy com o número, em 16 px lógicos
// × escala da tela, para o Windows não reamostrar. Cores lidas dos tokens do tema claro.
const SS = 4;
const token = (name) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();
function badgeImage(total, scale = window.devicePixelRatio || 1) {
  const size = Math.round(16 * Math.min(Math.max(scale, 1), 4));
  const big = document.createElement("canvas");
  big.width = big.height = size * SS;
  const ctx = big.getContext("2d");
  if (!ctx) return "";
  const family = token("--bt-font-family-sans") || "sans-serif";
  const s = size * SS;
  const c = s / 2;
  ctx.fillStyle = token("--bt-color-brand");
  ctx.beginPath();
  ctx.arc(c, c, c, 0, Math.PI * 2);
  ctx.fill();
  const over = total > 99;
  const digits = over ? "99" : String(total);
  const px = s * (digits.length > 1 ? 0.6 : 0.7);
  ctx.fillStyle = token("--bt-color-white");
  ctx.font = `700 ${px}px ${family}`;
  ctx.textAlign = "center";
  ctx.textBaseline = "alphabetic";
  const ascent = ctx.measureText(digits).actualBoundingBoxAscent || px * 0.72;
  ctx.fillText(digits, over ? c - s * 0.07 : c, c + ascent / 2, s * (over ? 0.66 : 0.8));
  if (over) {
    ctx.font = `700 ${s * 0.4}px ${family}`;
    ctx.fillText("+", c + s * 0.3, c + s * 0.02, s * 0.28);
  }
  const out = document.createElement("canvas");
  out.width = out.height = size;
  const small = out.getContext("2d");
  small.imageSmoothingEnabled = true;
  small.imageSmoothingQuality = "high";
  small.drawImage(big, 0, 0, size, size);
  return out.toDataURL("image/png");
}

/** Pedido do app: desenha o selo e devolve o PNG (data URL) junto do número do pedido. */
window.__railBadge = async (total, draw) => {
  await document.fonts.load("700 12px Manrope").catch(() => undefined);
  call("rail:badge", { draw, png: badgeImage(total) });
};

call("rail:ready");
