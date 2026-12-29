import assert from "node:assert/strict";
import { test } from "node:test";
import { issueEvidence, reports } from "./reports.mjs";
import { fixFor } from "./source.mjs";
import { tracker } from "./tracker.mjs";

const closed = "2026-12-22T00:00:00Z";
const issue = { number: 5, title: "Tabs freeze", state: "closed", state_reason: "completed", closed_at: closed, created_at: "2026-12-21T00:00:00Z" };
const pull = { number: 6, title: "Keep tabs responsive", body: "Fixes #5.", state: "closed", pull_request: { merged_at: closed } };
const commit = { hash: "a".repeat(40), title: "fix(tabs): keep tabs responsive (#6)", body: "", pull: 6, time: Date.parse(closed) };

test("a closing commit or the right merged PR is evidence, not a reference, an unrelated project or an older change", () => {
  const changes = [commit];
  assert.equal(fixFor(changes, issue), undefined);
  assert.equal(fixFor(changes, issue, [pull]), commit);
  assert.equal(fixFor(changes, pull), commit);
  assert.equal(fixFor([{ ...commit, time: 1 }], issue, [pull]), undefined);
  assert.equal(fixFor([{ ...commit, time: commit.time - 3600_000 }], issue, [pull]), undefined);
  for (const body of ["See #5", "Closes #50", "Fixes upstream/other#5", "> Fixes #5", "If it fixes #5"]) {
    assert.equal(fixFor([{ ...commit, body }], issue), undefined);
  }
  for (const body of ["Fixes #5.", "Closes obliqueco/elaris#5", "Resolved https://github.com/obliqueco/elaris/issues/5"]) {
    assert.equal(fixFor([{ ...commit, body }], issue).hash, commit.hash);
  }
  assert.equal(fixFor(changes, { ...issue, state_reason: "duplicate" }, [pull]), undefined);
});

test("only a published stable tag containing the change counts, even if dates suggest otherwise", async () => {
  const github = tracker(async url => Response.json(url.includes("/releases?") ? [
    { tag_name: "v0.5.0", created_at: "2026-12-27T00:00:00Z" },
    { tag_name: "v0.4.1-beta", prerelease: true, created_at: "2026-12-24T00:00:00Z" },
    { tag_name: "v0.4.0", created_at: "2026-12-21T00:00:00Z" },
  ] : [issue, pull]));
  await github.sync();
  const tags = ["0.4.1-beta"];
  const evidence = issueEvidence(github, { proof: async (item, linked) => ({ hash: fixFor([commit], item, linked).hash, tags }) });
  const sent = [];
  const filed = reports(github, async (_, text) => sent.push(text), undefined, evidence.proof);
  filed.add({ user: "sam", channel: "general", number: 5 });
  await filed.check();
  assert.equal(sent.length, 1);
  assert.match(await evidence.forQuery("has #5 shipped?"), /on main.*can’t verify/);
  assert.equal(filed.latest("sam", "staff"), undefined);
  assert.equal(filed.latest("pat", "general"), undefined);
  const message = { author: { id: "sam" }, channelId: "general" };
  assert.match(await evidence.lookup(message, "Aris what happened to my issue?", filed.latest), /#5 is closed/);
  tags.push("0.4.0");
  assert.match(await evidence.lookup(message, "Aris, is #5 released?", filed.latest), /included in Elaris 0\.4\.0/);
  await filed.check();
  await filed.check();
  assert.equal(sent.length, 2);
  assert.match(sent[1], /out now in Elaris 0\.4\.0/);
});
