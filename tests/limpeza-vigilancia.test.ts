import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { test } from "node:test";
import { Store } from "../server/db.ts";

test("banco antigo: abrir apaga tabelas e acessos da Vigilância e mantém o resto", () => {
  const file = join(mkdtempSync(join(tmpdir(), "inbox-vig-")), "inbox.db");
  new Store(file).setSetting("deepseek_key", "mantem");
  const raw = new DatabaseSync(file);
  raw.exec(`create table vigilancia_alertas (os_id text primary key, nivel text not null, saida_at integer not null, enviado_em integer not null);
    create table vigilancia_geocache (endereco text primary key, lat real not null, lon real not null, criado_em integer not null);
    insert into settings (key, value) values ('vigilancia_ativa', '1'), ('vigilancia_grupo_jid', 'x@g.us'), ('dv_client_secret', 's'),
      ('dv_environment_url', 'https://x'), ('infleet_token', 't'), ('tomtom_key', 'k'), ('vigilanciaX', 'fica');`);
  raw.close();

  const s = new Store(file);
  const check = new DatabaseSync(file);
  const tabelas = check.prepare("select name from sqlite_master where type = 'table' and name like 'vigilancia%'").all();
  const chaves = (check.prepare("select key from settings order by key").all() as { key: string }[]).map((r) => r.key);
  check.close();
  assert.deepEqual(tabelas, []);
  assert.deepEqual(chaves.filter((k) => /vigil|dv_|infleet|tomtom/.test(k)), ["vigilanciaX"]);
  assert.equal(s.getSetting("deepseek_key"), "mantem");
});
