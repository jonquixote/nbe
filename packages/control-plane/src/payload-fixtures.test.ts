//! The shared per-command payload fixture (hardening N10): one valid and
//! one invalid payload for every §16 command, in
//! `crates/nbe-protocol/tests/fixtures/command_payloads.json`, consumed
//! here against `CommandPayloadSchemas` and on the Rust side by the
//! mirror test. The strictness is the point: every command schema is
//! `.strict()`, so an unknown field is refused — a schema that quietly
//! becomes `.passthrough()` fails here. Coverage is exact in both
//! directions: a command added to either the schemas or the fixture
//! without the other fails this test.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

import { CommandNames, CommandPayloadSchemas, type CommandName } from "./protocol.js";

interface FixtureCase {
  name: string;
  payload: unknown;
}
interface Fixture {
  commands: Record<string, { valid: FixtureCase[]; invalid: FixtureCase[] }>;
}

const fixture = JSON.parse(
  readFileSync(new URL("../../../crates/nbe-protocol/tests/fixtures/command_payloads.json", import.meta.url), "utf8"),
) as Fixture;

test("the payload fixture covers exactly the command surface, no more, no less", () => {
  assert.deepEqual(Object.keys(fixture.commands).sort(), [...CommandNames].sort());
});

test("every fixture valid payload parses and every invalid one is refused", () => {
  for (const name of CommandNames) {
    const cases = fixture.commands[name];
    assert.ok(cases, `${name}: in the schemas but not the fixture`);
    assert.ok(cases.valid.length >= 1 && cases.invalid.length >= 1, `${name}: needs a valid and an invalid case`);
    const schema = CommandPayloadSchemas[name as CommandName];
    for (const c of cases.valid) {
      const r = schema.safeParse(c.payload);
      assert.ok(r.success, `${name} / ${c.name}: must parse — ${JSON.stringify(r.success ? null : r.error.issues)}`);
    }
    for (const c of cases.invalid) {
      assert.equal(schema.safeParse(c.payload).success, false, `${name} / ${c.name}: must be refused`);
    }
  }
});
