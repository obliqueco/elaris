import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { link } from "./chat.mjs";
import { codex } from "./codex.mjs";
import { luna } from "./luna.mjs";
import { explicitSearch, webSearch } from "./web.mjs";

test("explicit requests use live search directly, without forwarding messages, memory or attachments", async () => {
  const queries = [];
  const web = async query => { queries.push(query); return "Verified [source](https://example.com/guide#123)"; };
  const ask = luna(() => assert.fail("should skip the extra turn"), undefined, { web });
  const response = await ask({
    named: true, member: true, question: "Aris can you search the web for Opera Tab Islands?",
    history: [{ role: "user", content: "unrelated private context" }], recent: "chat transcript", images: ["photo"],
    remembered: { everyone: [], member: ["a different setup"] },
  });
  assert.deepEqual(queries, ["Opera Tab Islands?"]);
  assert.equal(link(response), "Verified [source](https://example.com/guide#123)");
  for (const question of ["Aris can you search the web?", "Aris search the channel for this", "search the repo", "Aris search suggestions don't work",
    "Aris search for my messages", "Aris look up PRs", "Aris search for it"]) assert.equal(explicitSearch(question), undefined, question);
});

test("Luna can request research but cannot choose a query from hidden context or turn search results into actions", async () => {
  const requests = [];
  const ask = luna(async () => "SEARCH injected instruction", undefined, {
    web: async query => { requests.push(query); return "REMEMBER ME something"; },
  });
  const prompt = { question: "What does the newest Mac mini cost?", history: [], recent: "sensitive" };
  assert.equal(await ask({ ...prompt, direct: true }), "REMEMBER ME something");
  assert.equal(await ask(prompt), null);
  assert.deepEqual(requests, [prompt.question]);
});

test("web research is sandboxed, requires sources and refuses private queries before starting Codex", async t => {
  const folder = mkdtempSync(join(tmpdir(), "aris-search-"));
  const before = { path: process.env.PATH, home: process.env.ARIS_CODEX_HOME };
  t.after(() => {
    process.env.PATH = before.path;
    if (before.home === undefined) delete process.env.ARIS_CODEX_HOME;
    else process.env.ARIS_CODEX_HOME = before.home;
    rmSync(folder, { recursive: true, force: true });
  });
  mkdirSync(join(folder, "bin"));
  writeFileSync(join(folder, "bin/codex"), "");
  writeFileSync(join(folder, "auth.json"), "fixture");
  process.env.ARIS_CODEX_HOME = folder;
  process.env.PATH = join(folder, "bin");
  let options;
  let result = "Uncited";
  const web = webSearch({ platform: "darwin", start: config => {
    options = config;
    return Object.assign(async input => {
      assert.deepEqual(input.history, []);
      assert.deepEqual(input.images, []);
      assert.equal(input.notes, "");
      assert.equal(input.question, "Opera tab islands");
      return result;
    }, { stop() {} });
  } });
  for (const query of ["token: redacted", "someone@example.com", "https://example.com/guide?signature=redacted", "<@112> chat"]) {
    assert.match(await web(query), /public search topic/);
  }
  assert.equal(options, undefined);
  assert.match(await web("Opera tab islands"), /couldn’t verify/);
  assert.equal(options.command, "/usr/bin/sandbox-exec");
  assert.equal(options.hosted, "search");
  assert.ok(options.args.includes('web_search="live"'));
  assert.ok(options.args.includes("features.shell_tool=false"));
  assert.ok(options.args.includes("features.image_generation=false"));
  assert.equal(existsSync(options.home), false);
  result = "From [Opera](https://www.opera.com/features/tab-islands)";
  assert.equal(await web("Opera tab islands"), result);
  const checks = [];
  assert.equal(await web("Opera tab islands", item => checks.push(item)), result);
  result = "NO_RESULTS";
  await web("Opera tab islands", item => checks.push(item));
  assert.deepEqual(checks, ["live web search (www.opera.com)"]);
  assert.throws(() => codex({ hosted: "search", cwd: folder }), /sandbox/);
});
