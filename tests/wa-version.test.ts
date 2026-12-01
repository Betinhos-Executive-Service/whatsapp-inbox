import assert from "node:assert/strict";
import { test } from "node:test";
import { latestVersion, newest, parseVersion, type WaVersion } from "../server/wa-version.ts";

const ok = (version: WaVersion, isLatest = true) => async () => ({ version, isLatest });
const fail = async () => {
  throw new Error("sem internet");
};

test("a versão guardada nunca regride para a do repositório do Baileys", () => {
  // Caso real de 01/12/2026: o Baileys dizia 1043857760 e o WhatsApp Web já estava em 1056670190.
  assert.deepEqual(newest([2, 3000, 1056670190], [2, 3000, 1043857760]), [2, 3000, 1056670190]);
  assert.deepEqual(newest(undefined, [2, 3000, 1]), [2, 3000, 1]);
  assert.deepEqual(newest([2, 3001, 0], [2, 3000, 9]), [2, 3001, 0]);
  assert.equal(newest(undefined, undefined), undefined);
});

test("vale a fonte mais nova; fonte que falhou ou só devolveu a embutida não conta", async () => {
  assert.deepEqual(await latestVersion([ok([2, 3000, 1056670190]), ok([2, 3000, 1043857760])]), [2, 3000, 1056670190]);
  assert.deepEqual(await latestVersion([fail, ok([2, 3000, 1043857760])]), [2, 3000, 1043857760]);
  assert.equal(await latestVersion([ok([2, 3000, 9], false), fail]), undefined);
});

test("fonte que não responde é abandonada no prazo, mesmo ignorando o signal", async () => {
  const hang = (o: RequestInit) => new Promise<never>((_, reject) => o.signal?.addEventListener("abort", () => reject(new Error("timeout"))));
  // Como o fetchLatestBaileysVersion: não repassa o signal ao fetch.
  const deaf = () => new Promise<never>(() => undefined);
  const t = Date.now();
  assert.deepEqual(await latestVersion([hang, deaf, ok([2, 3000, 5])], 50), [2, 3000, 5]);
  assert.ok(Date.now() - t < 2000);
});

test("versão guardada inválida conta como ausente", () => {
  assert.deepEqual(parseVersion("[2,3000,1056670190]"), [2, 3000, 1056670190]);
  for (const raw of [null, "", "lixo", "[2,3000]", '[2,"x",1]', "[2,3000,-1]"]) assert.equal(parseVersion(raw), undefined);
});
