import type { Prefs, Theme } from "./api.ts";

// Tema da interface. "system" segue o Windows e muda junto com ele. A escolha também fica no
// localStorage para o index.html aplicar antes da primeira pintura (sem piscar ao abrir).
const KEY = "inbox:theme";
const media = matchMedia("(prefers-color-scheme: dark)");
let current: Theme = "system";

function paint() {
  // O estilo Minimalista é só claro: ignora o tema sem apagar a escolha.
  const lightOnly = document.documentElement.dataset.style === "minimal";
  const dark = !lightOnly && (current === "dark" || (current === "system" && media.matches));
  document.documentElement.dataset.theme = dark ? "dark" : "light";
}
media.addEventListener("change", () => current === "system" && paint());

export function applyTheme(theme: Theme) {
  current = theme;
  paint();
  try {
    localStorage.setItem(KEY, theme);
  } catch {
    // preferência só deste computador
  }
}

export function storedTheme(): Theme {
  try {
    const t = localStorage.getItem(KEY);
    return t === "light" || t === "dark" ? t : "system";
  } catch {
    return "system";
  }
}

/** Opções de interface além do tema. Viram data-* no <html>; o CSS faz o resto. */
export type Appearance = Pick<Prefs, "uiStyle" | "accent" | "textSize" | "density" | "corners" | "reduceMotion">;
export const DEFAULT_APPEARANCE: Appearance = { uiStyle: "classic", accent: "blue", textSize: "normal", density: "comfortable", corners: "rounded", reduceMotion: false };

// Mesma chave lida pelo script do index.html antes da primeira pintura.
const APPEARANCE_KEY = "inbox:appearance";

export function applyAppearance(prefs: Appearance) {
  // Campos ausentes (servidor de outra versão) caem no padrão em vez de virar "undefined".
  const a: Appearance = {
    uiStyle: prefs.uiStyle ?? DEFAULT_APPEARANCE.uiStyle,
    accent: prefs.accent ?? DEFAULT_APPEARANCE.accent,
    textSize: prefs.textSize ?? DEFAULT_APPEARANCE.textSize,
    density: prefs.density ?? DEFAULT_APPEARANCE.density,
    corners: prefs.corners ?? DEFAULT_APPEARANCE.corners,
    reduceMotion: prefs.reduceMotion ?? DEFAULT_APPEARANCE.reduceMotion,
  };
  const d = document.documentElement.dataset;
  d.style = a.uiStyle;
  paint();
  d.accent = a.accent;
  d.textSize = a.textSize;
  d.density = a.density;
  d.corners = a.corners;
  d.motion = a.reduceMotion ? "reduced" : "full";
  try {
    localStorage.setItem(APPEARANCE_KEY, JSON.stringify(a));
  } catch {
    // só deixa de evitar o piscar na próxima abertura
  }
}

export function storedAppearance(): Appearance {
  try {
    const raw = JSON.parse(localStorage.getItem(APPEARANCE_KEY) ?? "{}") as Partial<Appearance>;
    return { ...DEFAULT_APPEARANCE, ...raw };
  } catch {
    return DEFAULT_APPEARANCE;
  }
}
