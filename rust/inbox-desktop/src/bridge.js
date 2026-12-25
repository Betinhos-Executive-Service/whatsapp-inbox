// Ponte `window.desktop` (porte de desktop/preload.ts): mesma interface que a UI já usa no Electron,
// agora chamando o comando Tauri `bridge`. O app empurra eventos por `window.__desktopEmit(canal, dados)`.
(() => {
  if (location.hostname !== "127.0.0.1" || !window.__TAURI_INTERNALS__) return;
  const call = (channel, args) =>
    window.__TAURI_INTERNALS__
      .invoke("bridge", { channel, args: args ?? null })
      // O Tauri rejeita com texto; a UI espera Error (usa e.message).
      .catch((e) => {
        throw new Error(typeof e === "string" ? e : (e && e.message) || String(e));
      });
  const send = (channel, args) => void call(channel, args).catch(() => undefined);
  const subs = new Map();
  const on = (channel) => (cb) => {
    if (!subs.has(channel)) subs.set(channel, new Set());
    subs.get(channel).add(cb);
    return () => subs.get(channel).delete(cb);
  };
  window.__desktopEmit = (channel, payload) => {
    for (const cb of subs.get(channel) ?? []) {
      try {
        cb(payload);
      } catch (e) {
        console.error(e);
      }
    }
  };
  const desktop = {
    getUpdate: () => call("update:get"),
    installUpdate: () => call("update:install"),
    checkUpdate: () => call("update:check"),
    listVersions: () => call("update:list"),
    installVersion: (version) => call("update:install-version", version),
    appInfo: () => call("app:info"),
    setUnread: (total, image) => send("app:unread", { total, image }),
    copyFile: (chatJid, id) => call("media:copy-files", { items: [{ chatJid, id }] }),
    copyFiles: (items, text) => call("media:copy-files", { items, text }),
    warmCopy: (chatJid, id) => send("media:warm", { chatJid, id }),
    copyImage: (chatJid, id) => call("media:copy-image", { chatJid, id }),
    openFile: (chatJid, id) => call("media:open", { chatJid, id }),
    saveExport: (chatJid, withMedia, defaultName) => call("chat:export", { chatJid, withMedia, defaultName }),
    onOpenChat: on("app:open-chat"),
    takeLink: () => call("app:take-link"),
    onLink: on("app:link"),
    accountInfo: () => call("account:info"),
    renameAccount: (name) => call("account:rename", name),
    addAccount: () => call("account:add"),
    focusWindow: () => send("app:focus"),
    // Só a janela flutuante do vídeo usa estes dois.
    videoBack: () => send("video:back"),
    videoClose: () => send("video:close"),
    onAccount: on("app:account"),
    onOpenSettings: on("app:open-settings"),
    onUpdate: on("update:state"),
    onRemind: on("update:remind"),
  };
  Object.defineProperty(window, "desktop", { value: Object.freeze(desktop), enumerable: true });
  // Links externos (target=_blank, Ctrl+clique, botão do meio) abrem no navegador padrão pelo app.
  // Substitui o script de cliques do tauri-plugin-opener (desligado em main.rs), que não tem permissão nas contas.
  const openLink = (e) => {
    if (e.defaultPrevented || (e.type === "click" && e.button !== 0) || (e.type === "auxclick" && e.button !== 1)) return;
    const a = e.target instanceof Element ? e.target.closest("a[href]") : null;
    if (!a) return;
    const url = new URL(a.href, location.href);
    if (!/^https?:$/.test(url.protocol) || url.origin === location.origin) return;
    if (e.type === "click" && a.target !== "_blank" && !e.ctrlKey && !e.shiftKey && !e.metaKey) return;
    e.preventDefault();
    call("app:open-url", url.href).catch((err) => console.error(err));
  };
  addEventListener("click", openLink);
  addEventListener("auxclick", openLink);
  // Ctrl+1…9 troca de conta, de qualquer lugar da janela.
  addEventListener("keydown", (e) => {
    if (e.ctrlKey && !e.altKey && !e.shiftKey && /^[1-9]$/.test(e.key)) {
      e.preventDefault();
      send("shortcut", Number(e.key));
    }
  }, true);
})();
