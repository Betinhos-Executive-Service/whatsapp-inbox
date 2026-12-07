import assert from "node:assert/strict";
import { test } from "node:test";
import { Store } from "../server/db.ts";
import { DEFAULT_PREFS, inQuietHours, prefsSchema, readPrefs, savePrefs } from "../server/prefs.ts";

// 12:00 UTC = 09:00 em São Paulo; 02:00 UTC = 23:00 do dia anterior em São Paulo.
const at = (iso: string) => new Date(iso);

test("preferências: padrão, gravação parcial e valor inválido ignorado", () => {
  const s = new Store(":memory:");
  assert.deepEqual(readPrefs(s), DEFAULT_PREFS);
  savePrefs(s, { notifySound: false });
  assert.equal(readPrefs(s).notifySound, false);
  assert.equal(readPrefs(s).notifyEnabled, true);
  s.setSetting("prefs", "{quebrado");
  assert.deepEqual(readPrefs(s), DEFAULT_PREFS);
});

test("aparência: padrão de quem já tinha preferências salvas, gravação e valor desconhecido recusado", () => {
  const s = new Store(":memory:");
  s.setSetting("prefs", JSON.stringify({ theme: "dark", notifySound: false }));
  const old = readPrefs(s);
  assert.equal(old.theme, "dark");
  assert.deepEqual([old.accent, old.textSize, old.density, old.corners, old.reduceMotion], ["blue", "normal", "comfortable", "rounded", false]);
  savePrefs(s, { accent: "green", textSize: "large", density: "compact", corners: "square", reduceMotion: true });
  const next = readPrefs(s);
  assert.deepEqual([next.accent, next.textSize, next.density, next.corners, next.reduceMotion, next.notifySound], ["green", "large", "compact", "square", true, false]);
  assert.equal(prefsSchema.partial().safeParse({ accent: "teal" }).success, false);
  assert.equal(prefsSchema.partial().safeParse({ textSize: "huge" }).success, false);
  assert.equal(old.uiStyle, "classic");
  savePrefs(s, { uiStyle: "glass" });
  assert.equal(readPrefs(s).uiStyle, "glass");
  assert.equal(prefsSchema.partial().safeParse({ uiStyle: "neon" }).success, false);
});

test("horário de silêncio no fuso de São Paulo, inclusive atravessando a meia-noite", () => {
  const night = { ...DEFAULT_PREFS, quietStart: "22:00", quietEnd: "07:00" };
  assert.equal(inQuietHours(night, at("2026-10-06T02:00:00Z")), true);
  assert.equal(inQuietHours(night, at("2026-10-06T12:00:00Z")), false);
  const lunch = { ...DEFAULT_PREFS, quietStart: "08:30", quietEnd: "10:00" };
  assert.equal(inQuietHours(lunch, at("2026-10-06T12:00:00Z")), true);
  assert.equal(inQuietHours(DEFAULT_PREFS, at("2026-10-06T02:00:00Z")), false);
});
