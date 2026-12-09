import { test } from "node:test";
import assert from "node:assert/strict";
import { createRefreshGate } from "../src/lib/refresh-gate.ts";

test("permite atualizar normalmente quando a janela está visível", () => {
  const gate = createRefreshGate();
  assert.equal(gate.isMinimized(), false);
  assert.equal(gate.request(), true);
  assert.equal(gate.hasPendingRefresh(), false);
});

test("consolida várias atualizações enquanto minimizado em uma só na restauração", () => {
  const gate = createRefreshGate();
  assert.equal(gate.setMinimized(true), false);
  assert.equal(gate.request(), false);
  assert.equal(gate.request(), false);
  assert.equal(gate.request(), false);
  assert.equal(gate.hasPendingRefresh(), true);

  assert.equal(gate.setMinimized(false), true);
  assert.equal(gate.hasPendingRefresh(), false);
  assert.equal(gate.setMinimized(false), false);
});

test("não solicita refresh ao restaurar se nada mudou", () => {
  const gate = createRefreshGate();
  gate.setMinimized(true);
  assert.equal(gate.setMinimized(false), false);
});

test("uma consulta em andamento pode ser adiada e retomada após restaurar", () => {
  const gate = createRefreshGate();
  assert.equal(gate.request(), true);
  gate.setMinimized(true);
  assert.equal(gate.request(), false);
  assert.equal(gate.setMinimized(false), true);
  assert.equal(gate.request(), true);
});
