import { test, describe } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { analyzeFile, resolveInheritChain, allArtifacts, inferType, HUNGARIAN } from '../src/lua_analyzer.js';

// Tiny fixtures written to a tmpdir so these tests don't depend on the shipped Lua corpus.
// Covers each discriminator path (class, data, shim-table-in-data-file, inherit-chain walk,
// config-alias field reads, super-call pattern, record_map schema inference).

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'lua-analyzer-'));
function fixture(name, body) {
  const p = path.join(tmp, name);
  fs.writeFileSync(p, body);
  return p;
}

describe('lua_analyzer — class mode', () => {
  test('inherit() + top-level function + self:X() + config-alias field reads', () => {
    const f = fixture('obj.lua', `
inherit("Base")
import("MrxUtil")

function Activated(self, tArgs)
  local tConfig = self:GetConfig()
  self:_SetState("active")
  if tConfig.bHero then
    return tConfig.vTarget
  end
end
`);
    const api = analyzeFile(f);
    assert.equal(api.kind, 'class');
    assert.equal(api.class, 'obj');
    assert.deepEqual(api.imports, ['MrxUtil']);
    assert.deepEqual(api.inherit_chain, ['obj', 'Base']);
    assert.equal(api.methods_defined.length, 1);
    assert.equal(api.methods_defined[0].name, 'Activated');
    const selfCalls = api.calls_on_self.map((c) => c.method);
    assert.ok(selfCalls.includes('GetConfig'), 'calls_on_self must include GetConfig');
    assert.ok(selfCalls.includes('_SetState'), 'calls_on_self must include _SetState');
    assert.ok(api.config_fields_read.includes('bHero'));
    assert.ok(api.config_fields_read.includes('vTarget'));
  });

  test('<Module>.X(self, ...) is classified as super call only when Module is in inherit chain', () => {
    const f = fixture('child.lua', `
inherit("Parent")
function Activated(self)
  Parent.Activated(self)
  Unrelated.DoThing(self)
end
`);
    const api = analyzeFile(f);
    const supers = api.calls_on_super.map((c) => `${c.module}.${c.method}`);
    assert.ok(supers.includes('Parent.Activated'));
    assert.ok(!supers.includes('Unrelated.DoThing'), 'super detection must require module in inherit chain');
  });

  test('self:GetMissionAncestor():X() flows into calls_on_mission_ancestor', () => {
    const f = fixture('mamma.lua', `
inherit("Base")
function Thing(self)
  self:GetMissionAncestor():RefreshPdaDisplay()
  local oMission = self:GetMissionAncestor()
  oMission:GetMissionId()
end
`);
    const api = analyzeFile(f);
    const methods = api.calls_on_mission_ancestor.map((c) => c.method);
    assert.ok(methods.includes('RefreshPdaDisplay'));
    assert.ok(methods.includes('GetMissionId'));
  });

  test('top-level function without inherit still classifies as class (base-class pattern)', () => {
    // mrxtask.lua in the shipped corpus has no inherit() but IS a class (defines Create).
    const f = fixture('base.lua', `
import("Something")
function Create(mModule, self)
  return setmetatable(self or {}, {__index = mModule})
end
function IsActive(self)
  return self._nState == 1
end
`);
    const api = analyzeFile(f);
    assert.equal(api.kind, 'class', 'file with top-level functions must classify as class even without inherit()');
    assert.equal(api.methods_defined.length, 2);
  });
});

describe('lua_analyzer — setmetatable parents', () => {
  test('top-level setmetatable(<own class>, {__index = Base}) makes Base the parent', () => {
    const f = fixture('Child.lua', `
if not Child then
  Child = {}
end
setmetatable(Child, {__index = Base})

function Child:Go()
  Base.Go(self)
end
`);
    const api = analyzeFile(f);
    assert.equal(api.kind, 'class');
    assert.deepEqual(api.inherit_chain, ['Child', 'Base']);
    assert.deepEqual(api.calls_on_super.map((c) => [c.module, c.method]), [['Base', 'Go']]);
  });

  test('a setmetatable on another table, or nested in a function, is not a parent', () => {
    const f = fixture('Other.lua', `
Other = {}
setmetatable(Helper, {__index = Base})
function Other.Make(t)
  return setmetatable(t, {__index = Other})
end
`);
    const api = analyzeFile(f);
    assert.deepEqual(api.inherit_chain, ['Other']);
  });

  test('a file with only a setmetatable parent and no functions is a class', () => {
    const f = fixture('Leaf.lua', `
Leaf = {}
setmetatable(Leaf, {__index = Trigger})
`);
    const api = analyzeFile(f);
    assert.equal(api.kind, 'class');
    assert.deepEqual(api.inherit_chain, ['Leaf', 'Trigger']);
  });
});

describe('lua_analyzer — data mode', () => {
  test('record_map table with schema union + required/count metadata', () => {
    const f = fixture('data.lua', `
tStuff = {
  Foo = { sName = "Foo", nValue = 1, bEnabled = true },
  Bar = { sName = "Bar", nValue = 2 },
  Baz = { sName = "Baz", bEnabled = false, tLayers = { "x", "y" } },
}
`);
    const api = analyzeFile(f);
    assert.equal(api.kind, 'data');
    const t = api.tables.find((t) => t.name === 'tStuff');
    assert.ok(t, 'tStuff table must be present');
    assert.equal(t.shape, 'record_map');
    assert.equal(t.record_count, 3);
    assert.deepEqual(Object.keys(t.record_schema).sort(), ['bEnabled', 'nValue', 'sName', 'tLayers']);
    assert.equal(t.record_schema.sName.count, 3);
    assert.equal(t.record_schema.sName.required, true);
    assert.equal(t.record_schema.nValue.required, false, 'nValue is absent from Baz, so not required');
    assert.equal(t.record_schema.sName.type, 'string');
    assert.equal(t.record_schema.nValue.type, 'number');
    assert.equal(t.record_schema.bEnabled.type, 'boolean');
    assert.equal(t.record_schema.tLayers.type, 'table');
  });

  test('ordered_list table (ipairs-shaped) + scalar module globals', () => {
    const f = fixture('lists.lua', `
_tStarters = { "AllStarter0", "ChiStarter0", "GurStarter0" }
nInGameCash = 0
`);
    const api = analyzeFile(f);
    assert.equal(api.kind, 'data');
    const t = api.tables.find((t) => t.name === '_tStarters');
    assert.ok(t);
    assert.equal(t.shape, 'ordered_list');
    assert.equal(t.record_count, 3);
    const scalar = api.tables.find((t) => t.name === 'nInGameCash');
    assert.ok(scalar);
    assert.equal(scalar.shape, 'scalar');
    assert.equal(scalar.value, 0);
  });

  test('data-mode file with namespaced function declarations collects methods under their receiver', () => {
    // Table-acts-as-class pattern: declare an object and attach methods via function T.M(self).
    const f = fixture('shim.lua', `
_FioDef001_ArenaClass = _FioDef001_ArenaClass or {}
function _FioDef001_ArenaClass.GetMissionId(self)     return "FioDef001" end
function _FioDef001_ArenaClass.GetName(self)          return "FioDef001Arena" end
function _FioDef001_ArenaClass.RefreshPdaDisplay(self) end
`);
    const api = analyzeFile(f);
    assert.equal(api.kind, 'class', 'module-scope function defs mean class-mode regardless of inherit');
    const shim = api.methods_defined
      .filter((m) => m.on === '_FioDef001_ArenaClass')
      .map((m) => m.name);
    assert.deepEqual(shim.sort(), ['GetMissionId', 'GetName', 'RefreshPdaDisplay']);
  });
});

describe('lua_analyzer — inherit chain walk', () => {
  test('resolveInheritChain follows parents through the loader and surfaces inherited_methods', () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'lua-chain-'));
    fs.writeFileSync(path.join(dir, 'base.lua'), `
function BaseMethod(self) end
function Create(self) end
`);
    fs.writeFileSync(path.join(dir, 'mid.lua'), `
inherit("base")
function MidMethod(self) end
`);
    fs.writeFileSync(path.join(dir, 'top.lua'), `
inherit("mid")
function TopMethod(self) end
`);
    const cache = allArtifacts(dir);
    const top = cache.get('top');
    assert.ok(top);
    const resolved = resolveInheritChain(top, (parent) => cache.get(parent) ?? cache.get(parent.toLowerCase()) ?? null);
    assert.deepEqual(resolved.inherit_chain, ['top', 'mid', 'base']);
    const inheritedNames = resolved.inherited_methods.map((m) => m.name).sort();
    assert.deepEqual(inheritedNames, ['BaseMethod', 'Create', 'MidMethod'].sort());
  });
});

describe('lua_analyzer — type inference', () => {
  test('Hungarian prefix fallback when the literal is not known', () => {
    assert.equal(inferType('bEnabled', null), 'boolean');
    assert.equal(inferType('nValue', null), 'number');
    assert.equal(inferType('sName', null), 'string');
    assert.equal(inferType('tLayers', null), 'table');
    assert.equal(inferType('fCallback', null), 'function');
    assert.equal(inferType('uGuid', null), 'userdata');
    assert.equal(inferType('oTask', null), HUNGARIAN.o);
    assert.equal(inferType('nothingSpecial', null), 'any');
  });

  test('literal type wins over Hungarian prefix', () => {
    assert.equal(inferType('bHero', { type: 'StringLiteral' }), 'string');
    assert.equal(inferType('xUnknown', { type: 'BooleanLiteral' }), 'boolean');
  });
});

// --- end-to-end: against the real shipped corpus ---------------------------
// The 321 scripts decompiled from the retail LuaScripts.luap (docs/saboteur-luacd/src, tracked in
// git). Expected values were read from an analyzer run over that tree on 2026-11-05.

const SHIPPED_LUA = path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([a-zA-Z]:)/, '$1')), '..', '..', '..', 'docs', 'saboteur-luacd', 'src');

describe('lua_analyzer — shipped-corpus integration', () => {
  test('the shipped corpus is present', () => {
    assert.ok(fs.existsSync(SHIPPED_LUA), `${SHIPPED_LUA} is missing — it is the git-tracked decompiled LuaScripts.luap corpus`);
  });

  test('every shipped script analyzes: 321 artifacts, 314 classes and 7 data modules', () => {
    const all = allArtifacts(SHIPPED_LUA);
    const kinds = {};
    for (const api of all.values()) kinds[api.kind] = (kinds[api.kind] ?? 0) + 1;
    assert.equal(all.size, 321);
    assert.deepEqual(kinds, { class: 314, data: 7 });
  });

  test('55 shipped classes declare a parent through setmetatable', () => {
    const all = allArtifacts(SHIPPED_LUA);
    const withParent = [...all.values()].filter((a) => (a.inherit_chain ?? []).length > 1);
    assert.equal(withParent.length, 55);
    // InteriorCheckPoint defines no functions; its parent alone makes it a class.
    assert.deepEqual(all.get('InteriorCheckPoint').inherit_chain, ['InteriorCheckPoint', 'Trigger']);
  });

  test('AttackAction — ScriptHelper parent, four methods at their source lines, chain resolves to AttractionPt', () => {
    const api = analyzeFile(path.join(SHIPPED_LUA, 'Experimental', 'AttackAction.lua'));
    assert.equal(api.kind, 'class');
    assert.equal(api.class, 'AttackAction');
    assert.deepEqual(api.inherit_chain, ['AttackAction', 'ScriptHelper']);
    const all = allArtifacts(SHIPPED_LUA);
    const resolved = resolveInheritChain(api, (n) => all.get(n));
    assert.deepEqual(resolved.inherit_chain, ['AttackAction', 'ScriptHelper', 'AttractionPt']);
    assert.equal(resolved.inherited_methods.length, 11);
    assert.deepEqual(
      api.methods_defined.map((m) => [m.on, m.name, m.line]),
      [['AttackAction', 'OnEnter', 8], ['AttackAction', 'Activate', 15], ['AttackAction', 'Enable', 27], ['AttackAction', 'Disable', 31]],
    );
  });

  test('__MagicNumbers — data module whose constants are scalar tables', () => {
    const all = allArtifacts(SHIPPED_LUA);
    const api = all.get('__MagicNumbers');
    assert.ok(api, '__MagicNumbers must be an artifact');
    assert.equal(api.kind, 'data');
    const t = api.tables.find((x) => x.name === 'cTEAM_NAZI');
    assert.ok(t, '__MagicNumbers must expose cTEAM_NAZI');
    assert.equal(t.shape, 'scalar');
  });
});
