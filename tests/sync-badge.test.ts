import assert from "node:assert/strict";
import { mock, test } from "node:test";
import { createSyncDone, createSyncEnd, syncBadge, SYNC_DONE_MS, type SyncInput } from "../ui/sync-badge.ts";

const on = (received?: number): SyncInput => ({ status: "conectado", syncing: true, received });
const idle: SyncInput = { status: "conectado", syncing: false };

test("sincronizando sem mensagem ou em servidor antigo mostra Atualizando", () => {
  assert.deepEqual(syncBadge(on(0), null), { tone: "neutral", icon: "spin", label: "Atualizando", title: syncBadge(on(0), null)!.title });
  assert.equal(syncBadge(on(undefined), null)?.label, "Atualizando");
});

test("sincronizando com mensagens mostra a contagem em tom de aviso", () => {
  const b = syncBadge(on(128), null)!;
  assert.equal(b.label, "Recebendo 128 mensagens");
  assert.equal(b.tone, "warning");
  assert.equal(b.icon, "spin");
  assert.equal(syncBadge(on(1), null)?.label, "Recebendo 1 mensagem");
  assert.equal(syncBadge(on(1280), null)?.label, "Recebendo 1.280 mensagens");
});

test("terminou: Tudo em dia com a contagem, ou o selo comum quando foram 0", () => {
  const b = syncBadge(idle, 128)!;
  assert.equal(b.label, "Tudo em dia · 128 recebidas");
  assert.equal(b.tone, "success");
  assert.equal(b.icon, "check");
  assert.equal(syncBadge(idle, 1)?.label, "Tudo em dia · 1 recebida");
  assert.equal(syncBadge(idle, 0), null);
  assert.equal(syncBadge(idle, null), null);
});

test("desconectado e reconectando seguem o selo de conexão", () => {
  for (const status of ["iniciando", "qr", "reconectando", "desconectado"] as const) {
    assert.equal(syncBadge({ status, syncing: true, received: 9 }, 5), null);
  }
});

test("Tudo em dia some depois de 3 s e o timer é limpo ao desmontar", () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const seen: (number | null)[] = [];
    const t = createSyncDone((d) => seen.push(d));
    t.update(on(0));
    t.update(on(128));
    t.update(idle);
    assert.deepEqual(seen, [128]);
    mock.timers.tick(SYNC_DONE_MS - 1);
    assert.deepEqual(seen, [128]);
    mock.timers.tick(1);
    assert.deepEqual(seen, [128, null]);
    // desmontar durante o aviso: o timer não dispara depois
    t.update(on(5));
    t.update(idle);
    t.dispose();
    mock.timers.tick(SYNC_DONE_MS * 2);
    assert.deepEqual(seen, [128, null, 5]);
  } finally {
    mock.timers.reset();
  }
});

test("fila com 0 mensagens não avisa; nova fila ou queda durante o aviso o encerram", () => {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    const seen: (number | null)[] = [];
    const t = createSyncDone((d) => seen.push(d));
    t.update(on(0));
    t.update(idle);
    assert.deepEqual(seen, []);
    t.update(on(7));
    t.update(idle);
    t.update(on(1));
    assert.deepEqual(seen, [7, null]);
    t.update(idle);
    t.update({ status: "reconectando", syncing: false });
    assert.deepEqual(seen, [7, null, 1, null]);
    mock.timers.tick(SYNC_DONE_MS * 2);
    assert.deepEqual(seen, [7, null, 1, null]);
    t.dispose();
  } finally {
    mock.timers.reset();
  }
});

test("fila curta que termina pelo aviso antes do 1º tique mostra Tudo em dia com o N do estado final", () => {
  const seen: (number | null)[] = [];
  const t = createSyncDone((d) => seen.push(d), 3000);
  t.update(on(0));
  t.update({ status: "conectado", syncing: false, received: 30 });
  t.update(on(5));
  t.update({ status: "conectado", syncing: false, received: 12 });
  t.dispose();
  assert.deepEqual(seen, [30, null, 12]);
});

test("fim da fila pede uma releitura da lista (uma vez por fila); queda ou nova fila não", () => {
  let ends = 0;
  const end = createSyncEnd(() => ends++);
  end(on(0));
  end(on(3));
  assert.equal(ends, 0);
  end(idle);
  end(idle);
  assert.equal(ends, 1);
  end(on(1));
  end({ status: "reconectando", syncing: false });
  assert.equal(ends, 1, "queda no meio da fila não é fim da fila");
  end(on(0));
  end(idle);
  assert.equal(ends, 2);
});
