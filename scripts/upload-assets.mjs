// Envio dos instaladores à release em rascunho (pnpm release e pnpm release:tauri).
import { statSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { basename } from "node:path";
import { root } from "./ui-build.mjs";

/**
 * Envia cada arquivo com novas tentativas e confere os tamanhos no GitHub. A release ainda é
 * rascunho; o scripts/release.mjs finish a libera quando Windows e Linux terminaram.
 */
export async function uploadAssets(version, files, feed) {
  const tag = `v${version}`;
  const repo = "Betinhos-Executive-Service/whatsapp-inbox";
  const gh = (...args) => execFileSync("gh", [...args, "-R", repo], { cwd: root, encoding: "utf8" }).trim();
  const send = async (list) => {
    for (const file of list) {
      for (let attempt = 1; ; attempt++) {
        try {
          gh("release", "upload", tag, file, "--clobber");
          break;
        } catch (error) {
          if (attempt >= 5) throw new Error(`Falha ao enviar ${basename(file)} depois de 5 tentativas: ${error.message}`);
          console.warn(`Envio de ${basename(file)} falhou (tentativa ${attempt}); tentando de novo…`);
          await new Promise((r) => setTimeout(r, 3000 * attempt));
        }
      }
    }
    const remote = JSON.parse(gh("release", "view", tag, "--json", "assets")).assets;
    for (const file of list) {
      const name = basename(file);
      const found = remote.find((a) => a.name === name);
      if (!found || found.size !== statSync(file).size) throw new Error(`Arquivo ${name} não confere no GitHub; a release ficou em rascunho.`);
    }
  };
  // O latest*.yml vai só depois dos instaladores conferidos: o finish libera a versão ao vê-lo.
  await send(files.filter((f) => /\.(exe|AppImage|blockmap)$/.test(f)));
  await send([feed]);
  console.log(`Instalador ${process.platform === "linux" ? "Linux" : "Windows"} enviado à versão ${tag} (rascunho).`);
}
