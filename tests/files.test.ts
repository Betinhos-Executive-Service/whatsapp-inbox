import assert from "node:assert/strict";
import { test } from "node:test";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { requestLine } from "../desktop/clipboard-files.ts";
import { bundleNames, bundlePaths, fileNameFromDisposition, mediaToTemp, safeFileName } from "../desktop/files.ts";
import { opensInline, servedType } from "../server/http.ts";
import { downloadName } from "../server/mime.ts";

test("nome de arquivo seguro no Windows", () => {
  assert.equal(safeFileName("JULIAN LOPEZ.pdf"), "JULIAN LOPEZ.pdf");
  assert.equal(safeFileName('a<b>:c"d/e\\f|g?h*.pdf'), "a_b__c_d_e_f_g_h_.pdf");
  assert.equal(safeFileName("relatório. "), "relatório");
  assert.equal(safeFileName("CON.txt"), "arquivo_CON.txt");
  assert.equal(safeFileName(""), "arquivo");
  assert.equal(safeFileName(`${"a".repeat(200)}.pdf`), `${"a".repeat(146)}.pdf`);
});

test("nome vindo do content-disposition", () => {
  assert.equal(fileNameFromDisposition("attachment; filename*=UTF-8''Recibo%20n%C2%BA%201.pdf"), "Recibo nº 1.pdf");
  assert.equal(fileNameFromDisposition('attachment; filename="backup.db"'), "backup.db");
  assert.equal(fileNameFromDisposition(null), null);
});

test("documento sem tipo ganha o tipo pela extensão para abrir na visualização", () => {
  assert.equal(servedType("application/octet-stream", "fatura.PDF"), "application/pdf");
  assert.equal(servedType("application/pdf", "x.bin"), "application/pdf");
  assert.equal(servedType("application/octet-stream", "pagina.html"), "application/octet-stream");
  assert.equal(servedType("", null), "application/octet-stream");
});

test("só mídia, PDF e texto puro abrem no navegador; o resto baixa", () => {
  const served = (declared: string) => servedType(declared, null);
  assert.equal(served(" Audio/OGG ; codecs=opus"), "audio/ogg");
  assert.equal(served("image/png;,text/html"), "image/png");
  assert.equal(served("image/png\n"), "image/png");
  for (const garbage of ["image/png, text/html", "image/png,text/html", "image/svg+xml x", "image/é", "image/", "/png", "html", ""]) assert.equal(served(garbage), "application/octet-stream", garbage);
  assert.equal(servedType("image/png, text/html", "a.pdf"), "application/pdf");
  for (const type of ["application/pdf", "image/png", "IMAGE/JPEG", "video/mp4", "audio/ogg; codecs=opus", "text/plain; charset=utf-8", "text/csv", "application/json", "application/pdf;,text/html"]) assert.ok(opensInline(served(type)), type);
  for (const type of ["text/html", " Text/HTML ; charset=utf-8", "image/svg+xml", "image/x+xml", "video/x+xml", "application/xhtml+xml", "text/xml", "application/xml", "application/octet-stream", "application/msword", "text/javascript", "image/png, text/html", "image/svg+xml x"])
    assert.ok(!opensInline(served(type)), type);
  assert.ok(!opensInline("image/png, text/html"));
});

test("nome baixado: ponto no nome não vale como extensão", () => {
  assert.equal(downloadName("application/pdf", "Booking #38.155 receipt"), "Booking #38.155 receipt.pdf");
  assert.equal(downloadName("application/pdf", "Recibo Booking.com"), "Recibo Booking.com.pdf");
  assert.equal(downloadName("application/pdf", "Fatura 12.2026"), "Fatura 12.2026.pdf");
  assert.equal(downloadName("application/pdf", "fatura.PDF"), "fatura.PDF");
  assert.equal(downloadName("audio/ogg; codecs=opus", "voz.opus"), "voz.opus");
  assert.equal(downloadName("application/octet-stream", "planta.dwg"), "planta.dwg");
  assert.equal(downloadName("image/png", "  "), "arquivo.png");
  assert.equal(downloadName("application/msword", "Proposta 12.2026"), "Proposta 12.2026.doc");
  assert.equal(downloadName("audio/ogg", "voz.oga"), "voz.oga");
});

test("vários arquivos: nomes repetidos ganham sufixo, sem diferenciar maiúsculas", () => {
  assert.deepEqual(bundleNames(["imagem.jpg", "Imagem.jpg", "nota.pdf", "imagem.jpg", "sem-extensao", "sem-extensao"]), ["imagem.jpg", "Imagem (2).jpg", "nota.pdf", "imagem (3).jpg", "sem-extensao", "sem-extensao (2)"]);
});

test("vários arquivos: quem repete o nome vira cópia renomeada na própria pasta", async () => {
  const dir = await mkdtemp(join(tmpdir(), "inbox-bundle-"));
  try {
    const a = join(dir, "a", "imagem.jpg");
    const b = join(dir, "b", "imagem.jpg");
    for (const [path, body] of [[a, "A"], [b, "B"]] as const) {
      await mkdir(dirname(path), { recursive: true });
      await writeFile(path, body);
    }
    const paths = await bundlePaths([a, b, a]);
    assert.deepEqual(paths, [a, join(dir, "b", "imagem (2).jpg")]);
    assert.equal(await readFile(paths[1]!, "utf8"), "B");
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test("mídia para arquivo: a segunda cópia não baixa de novo; arquivo apagado volta a baixar", async () => {
  const dir = await mkdtemp(join(tmpdir(), "inbox-media-"));
  let hits = 0;
  const server = createServer((_req, res) => {
    hits++;
    res.writeHead(200, { "content-disposition": "attachment; filename*=UTF-8''relat%C3%B3rio.pdf" });
    res.end("pdf");
  });
  await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
  try {
    const origin = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
    const [one, two] = await Promise.all([mediaToTemp(origin, "c@s.whatsapp.net", "M1", dir), mediaToTemp(origin, "c@s.whatsapp.net", "M1", dir)]);
    assert.equal(one, two);
    assert.equal(basename(one), "relatório.pdf");
    assert.equal(await mediaToTemp(origin, "c@s.whatsapp.net", "M1", dir), one);
    assert.equal(hits, 1);
    await rm(one);
    assert.equal(await readFile(await mediaToTemp(origin, "c@s.whatsapp.net", "M1", dir), "utf8"), "pdf");
    assert.equal(hits, 2);
  } finally {
    server.close();
    await rm(dir, { recursive: true, force: true });
  }
});

test("pedido de cópia: uma linha só com ASCII, acentos escapados", () => {
  const line = requestLine(["C:\Temp\relatório ação.pdf"], "olá\n“mundo”");
  assert.match(line, /^[\x20-\x7e]+$/);
  assert.deepEqual(JSON.parse(line), { paths: ["C:\Temp\relatório ação.pdf"], text: "olá\n“mundo”" });
});
