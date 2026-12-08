// pnpm exe:tauri     → gera o instalador Tauri deste sistema em release/ (sem publicar)
// pnpm release:tauri → (CI) gera o instalador na versão já gravada e o envia à release em rascunho
//                      criada por scripts/release.mjs prepare
// Os nomes e o latest*.yml seguem o formato do electron-builder: o Electron instalado se atualiza
// para o Tauri pelo mesmo feed, e o atualizador do Tauri (rust/inbox-desktop/src/updates.rs) lê o mesmo.
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { copyFile, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { basename, resolve } from "node:path";
import * as esbuild from "esbuild";
import { bumpVersion, copyHtml, root, uiOptions } from "./ui-build.mjs";
import { uploadAssets } from "./upload-assets.mjs";

const release = process.argv.includes("--publish");
const linux = process.platform === "linux";

if (release && !process.env.GITHUB_ACTIONS) throw new Error("pnpm release:tauri só roda no workflow da main.");
if (release && execFileSync("git", ["status", "--porcelain"], { cwd: root, encoding: "utf8" }).trim()) {
  throw new Error("Há alterações sem commit. Faça o commit antes de publicar.");
}

const build = await bumpVersion({ bump: !release });
await rm(resolve(root, "dist"), { recursive: true, force: true });
const ui = await esbuild.build(uiOptions(build));
await copyHtml(ui.metafile);

const desktop = resolve(root, "rust", "inbox-desktop");
execFileSync("pnpm", ["exec", "tauri", "build", "--ci", "--bundles", linux ? "appimage" : "nsis"], {
  cwd: desktop,
  stdio: "inherit",
  shell: process.platform === "win32",
  windowsHide: true,
});

const bundle = resolve(root, "rust", "target", "release", "bundle", linux ? "appimage" : "nsis");
const built = linux ? `WhatsApp Inbox_${build.version}_amd64.AppImage` : `WhatsApp Inbox_${build.version}_x64-setup.exe`;

const out = resolve(root, "release");
await mkdir(out, { recursive: true });
const name = linux ? "WhatsApp-Inbox.AppImage" : `WhatsApp-Inbox-Setup-${build.version}.exe`;
const installer = resolve(out, name);
await copyFile(resolve(bundle, built), installer);
// Antes de publicar: o AppImage leva as bibliotecas do sistema que o gerou e não pode exigir glibc
// mais nova que a do Ubuntu 24.04 (gerado no ubuntu-latest 26.04, não abria no Mint 22).
if (linux) execFileSync(resolve(root, "scripts", "ci", "appimage-glibc.sh"), [installer], { stdio: "inherit" });

const bytes = await readFile(installer);
const sha512 = createHash("sha512").update(bytes).digest("base64");
const size = bytes.length;
const feed = resolve(out, linux ? "latest-linux.yml" : "latest.yml");
await writeFile(
  feed,
  `version: ${build.version}\nfiles:\n  - url: ${name}\n    sha512: ${sha512}\n    size: ${size}\npath: ${name}\nsha512: ${sha512}\nreleaseDate: '${new Date().toISOString()}'\n`,
);

if (release) await uploadAssets(build.version, [installer], feed);
else console.log(`Instalador pronto: ${installer} (${basename(feed)} ao lado)`);
