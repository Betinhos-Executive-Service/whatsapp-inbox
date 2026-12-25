import assert from "node:assert/strict";
import { test } from "node:test";
import { isLockShortcut, newPasswordError, waitText } from "../ui/lock-state.ts";

test("senha nova: curta e diferente dão erro no campo certo", () => {
  assert.equal(newPasswordError("12345", "12345")?.field, "password");
  // Emoji conta 1 caractere, como no servidor (em UTF-16 seriam 2).
  assert.equal(newPasswordError("😀😀😀", "😀😀😀")?.field, "password");
  assert.equal(newPasswordError("segredo1", "segredo2")?.field, "repeat");
  assert.equal(newPasswordError("segredo1", "segredo1"), null);
});

test("Ctrl+Shift+L bloqueia; Ctrl+L e Ctrl+Alt+Shift+L não", () => {
  const key = { ctrlKey: true, metaKey: false, shiftKey: true, altKey: false, key: "L" };
  assert.equal(isLockShortcut(key), true);
  assert.equal(isLockShortcut({ ...key, shiftKey: false, key: "l" }), false);
  assert.equal(isLockShortcut({ ...key, altKey: true }), false);
});

test("espera arredonda para cima e some no fim", () => {
  assert.equal(waitText(1), "Tente de novo em 1 s");
  assert.equal(waitText(7001), "Tente de novo em 8 s");
  assert.equal(waitText(0), null);
});
