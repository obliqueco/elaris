import assert from "node:assert/strict";
import { test } from "node:test";
import { issueEvidence, reports } from "./reports.mjs";
import { fixFor, source } from "./source.mjs";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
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

test("closing references are extracted from the full body before shortening the display excerpt", async () => {
  const github = tracker(async () => Response.json([
    { ...pull, number: 6, body: "x".repeat(2992) + "\nFixes #50" },
    { ...pull, number: 7, body: "x".repeat(4000) + "\nFixes #5." },
  ]));
  await github.sync();
  assert.deepEqual(github.closing(5).map(x => x.number), [7]);
  assert.deepEqual(github.closing(50).map(x => x.number), [6]);
});

test("a standard merge revert removes the merged branch's fixes from release evidence", async t => {
  const cwd = mkdtempSync(join(tmpdir(), "aris-revert-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const git = (...args) => execFileSync("git", ["-c", "user.name=Fixture", "-c", "user.email=fixture@example.test", ...args],
    { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
  git("init", "-b", "main");
  writeFileSync(join(cwd, "browser"), "broken");
  git("add", "browser");
  git("commit", "-m", "Initial");
  git("switch", "-c", "fix");
  writeFileSync(join(cwd, "browser"), "fixed");
  git("commit", "-am", "fix: browser", "-m", "Fixes #5.");
  const fix = git("rev-parse", "HEAD");
  git("switch", "main");
  git("merge", "--no-ff", "fix", "-m", "Merge pull request #6 from fixture/fix");
  const merge = git("rev-parse", "HEAD");
  git("update-ref", "refs/aris/main", merge);
  git("update-ref", "refs/aris/tags/v0.4.0", merge);
  const before = await source({ cwd, ref: "refs/aris/main" }).proof(issue);
  assert.equal(before.hash, fix);
  assert.deepEqual(before.tags, ["0.4.0"]);
  git("revert", "--no-edit", "-m", "1", merge);
  const reverted = git("rev-parse", "HEAD");
  git("update-ref", "refs/aris/main", reverted);
  git("update-ref", "refs/aris/tags/v0.5.0", reverted);
  const after = source({ cwd, ref: "refs/aris/main" });
  assert.equal(await after.proof(issue), undefined);
  assert.ok(!(await after.changes()).some(change => change.hash === fix || change.hash === merge));
});

test("a linked merge cannot hide a reverted fix and only tags retaining that fix qualify", async t => {
  const cwd = mkdtempSync(join(tmpdir(), "aris-tag-proof-"));
  t.after(() => rmSync(cwd, { recursive: true, force: true }));
  const git = (args, input) => execFileSync("git", args, { cwd, input, encoding: "utf8" }).trim();
  git(["init", "--bare", "--quiet", "--object-format=sha1"]);
  const tree = git(["mktree"], "");
  const identity = `Fixture <test@example.invalid> ${Date.parse(closed) / 1000} +0000`;
  const make = (text, ...parents) => git(["hash-object", "-t", "commit", "-w", "--stdin"],
    [`tree ${tree}`, ...parents.map(hash => `parent ${hash}`), `author ${identity}`, `committer ${identity}`, "", text, ""].join("\n"));
  const base = make("Base");
  const fix = make("Fix tabs\n\nFixes #5", base);
  const docs = make("Update docs", fix);
  const merge = make("Merge pull request #6 from fixture", base, docs);
  const undo = make(`Revert fix\n\nThis reverts commit ${fix}.`, merge);
  const restored = make(`Restore fix\n\nThis reverts commit ${undo}.`, undo);
  const at = hash => {
    git(["update-ref", "refs/aris/main", hash]);
    return source({ cwd, ref: "refs/aris/main" });
  };
  assert.equal((await at(merge).proof(issue, [pull])).hash, merge);
  const undoDocs = make(`Revert docs\n\nThis reverts commit ${docs}.`, merge);
  assert.equal((await at(undoDocs).proof(issue, [pull])).hash, merge);
  const abandoned = make(`Revert attempt\n\nThis reverts commit ${fix}.`, fix);
  const replacement = make("Use another fix\n\nFixes #5", abandoned);
  const revised = make("Merge pull request #6 from fixture", base, replacement);
  assert.equal((await at(revised).proof(pull)).hash, revised);
  assert.equal((await at(revised).proof(issue, [pull])).hash, revised);
  const removed = make(`Revert replacement\n\nThis reverts commit ${replacement}.`, revised);
  assert.equal(await at(removed).proof(pull), undefined);
  assert.equal(await at(removed).proof(issue, [pull]), undefined);
  git(["update-ref", "refs/aris/tags/v0.4.0", undo]);
  assert.equal(await at(undo).proof(issue, [pull]), undefined);
  const main = at(restored);
  assert.deepEqual(await main.proof(issue), { hash: fix, tags: [] });
  assert.deepEqual(await main.proof(issue, [pull]), { hash: merge, tags: [] });
  git(["update-ref", "refs/aris/tags/v0.5.0", restored]);
  assert.deepEqual((await main.proof(issue)).tags, ["0.5.0"]);
  assert.deepEqual((await main.proof(issue, [pull])).tags, ["0.5.0"]);
});
