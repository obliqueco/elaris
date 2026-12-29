import assert from "node:assert/strict";
import { test } from "node:test";
import { MessageType } from "discord.js";
import { chat } from "./chat.mjs";
import { draft, quickDraft, release } from "./draft.mjs";
import { issues } from "./issues.mjs";
import { luna } from "./luna.mjs";

const description = "On higher than 60hz screens everything feels choppy and stutters on macOS";
const question = `Aris make an issue in GitHub pls \n\nmacOS \nv0.5.0 dev \n\n${description}`;
const fields = { kind: "bug", title: "Stuttering above 60 Hz", description, version: "0.5.0 dev", os: "macOS" };

test("a complete multiline Discord report goes straight to a confirmable preview without Luna", async () => {
  const ask = luna(() => assert.fail("no model call"));
  const { report } = await ask({ question, named: true, history: [] });
  assert.deepEqual(report, { ...fields, title: description, version: "0.5.0-dev", os: "macos" });
  const { offer } = issues({ guildId: "g", channels: new Set(["c"]) }, () => assert.fail("not confirmed"));
  const sent = await offer({ guildId: "g", channelId: "c", author: { id: "a" }, reply: async data => ({
    ...data, awaitMessageComponent: async () => ({ customId: "cancel", update() {} }),
  }) }, report);
  assert.match(sent.content, /Post this publicly[^]*Elaris: 0\.5\.0-dev\nOS: macos[^]*stutters/);
  assert.equal(sent.components[0].components[0].data.custom_id, "publish");
  assert.equal(quickDraft(question.replace("make", "do not make")), undefined);
  assert.match(quickDraft(question.replace(description, "Security bug: private key disclosed")), /privately/);
});

test("a bug in the suggestion list still needs and keeps the reporter's setup", () => {
  const header = "File a bug where the suggestion list flickers";
  const details = "The list flickers every time I type a space.";
  assert.equal(quickDraft(`${header}\n${details}`), undefined);
  assert.deepEqual(quickDraft(`${header}\nmacOS 0.4.0\n${details}`).report,
    { kind: "bug", title: details, description: details, os: "macos", version: "0.4.0" });
});

test("chat and slash suggestions preview and confirm without a machine setup", async () => {
  const idea = "Let me bind shortcuts to extension commands.";
  const suggestion = { kind: "suggestion", title: idea, description: idea };
  assert.deepEqual(quickDraft(`Aris create a feature request\n${idea}`), { report: suggestion });
  assert.equal(quickDraft("Aris create a feature request\nwhatever Alex said above"), undefined);
  const published = [];
  const submit = issues({ guildId: "g", channels: new Set(["c"]) }, async (_, { body }) => {
    published.push(JSON.parse(body));
    return Response.json({ url: "https://github.com/obliqueco/elaris/issues/42" }, { status: 201 });
  });
  const replies = [];
  const send = fields => submit({
    guildId: "g", channelId: "c", commandName: "issue", user: { id: "member" }, isChatInputCommand: () => true,
    options: { getString(key, required) { if (required) assert.ok(fields[key]); return fields[key] ?? null; } },
    editReply() {}, reply: async data => {
      replies.push(data.content);
      return { resource: { message: { awaitMessageComponent: async () => {
        assert.equal(published.length, 0);
        return { customId: "publish", update() {} };
      } } } };
    },
  });
  await send(suggestion);
  assert.doesNotMatch(replies[0], /undefined|OS:|Elaris:/);
  await send({ ...suggestion, kind: "bug" });
  assert.match(replies[1], /OS and exact Elaris version/);
  assert.deepEqual(published, [{ ...suggestion, public: true }]);
});

test("offline report previews remember the actual outcome, not a promise to publish", async () => {
  const scope = { guildId: "g", channels: new Set(["c"]), community: new Set(["c"]) };
  for (const choice of ["cancel", "publish"]) {
    const replies = [];
    const { offer } = issues(scope, async () => Response.json({ url: "https://github.com/obliqueco/elaris/issues/42" }, { status: 201 }));
    const send = chat(scope, () => assert.fail("no model call"), offer, Date.now, { health: { down: () => true } });
    const say = content => send({
      id: String(replies.length + 1), content, type: MessageType.Default, channelId: "c", guildId: "g", author: { id: "sam" },
      client: { user: { id: "123" } }, mentions: { users: new Map() },
      reply: async data => {
        replies.push(data.content);
        return { id: "preview", edit: () => {}, awaitMessageComponent: async () => ({ customId: choice, update() {} }) };
      },
    });
    await say(question);
    assert.match(replies[0], /Post this publicly/);
    await new Promise(setImmediate);
    await say("Aris did you file the issue?");
    assert.match(replies[1], choice === "cancel" ? /Cancelled.*Nothing posted/ : /Filed: .*issues\/42/);
  }
});

test("normalize build labels for chat and slash reports without accepting malformed versions", () => {
  for (const version of ["0.5.0-dev", "v0.5.0 dev", "v0.5.0 (dev)", "0.5.0 DEV"]) {
    assert.equal(release(version), "0.5.0-dev");
  }
  assert.equal(release("v0.4.0-beta.1"), "0.4.0-beta.1");
  for (const version of ["0.5", "v0.5.0.2", "0.5.0-foo!", "not 0.5.0", "latest"]) assert.equal(release(version), undefined);
});

test("a follow-up reuses the reporter’s own build, not the model’s guess or another member’s setup", async () => {
  const ask = luna(async () => `ISSUE ${JSON.stringify(fields)}`);
  const input = { question: "just file it", engaged: true, recent: "Pat: I have Linux 0.4.0",
    history: [{ role: "user", content: `${description}, v0.5.0 (dev)` }, { role: "assistant", content: "File it?" }] };
  assert.deepEqual((await ask(input)).report, { ...fields, version: "0.5.0-dev", os: "macos" });
  const missing = await ask({ ...input, history: [{ role: "user", content: "File a bug, it stutters on my Mac" }] });
  assert.match(missing, /exact version/);
  assert.doesNotMatch(missing, /your OS/);
  assert.match(draft(fields, "File a bug: stuttering in v0.5.0 dev"), /your OS/);
  assert.match(draft(fields, "File a bug: stuttering in 10.5.0 and 20.5.0 on Linux"), /exact version/);
  assert.match(draft(fields, "Report an XSS vulnerability on macOS 0.5.0"), /privately/);
});

test("a Linux follow-up can use the same member’s earlier build after restart without a blanket cooldown", async () => {
  const ask = luna(async () => `ISSUE ${JSON.stringify({ ...fields, title: "Stutter above 60 Hz", description: "The window stutters above 60 Hz." })}`);
  const { report } = await ask({ question: "Aris file another issue for linux too\nsame thing", named: true, open: true,
    history: [], own: [question], recent: "Pat: I run Fedora v0.3.0" });
  assert.equal(report.os, "linux");
  assert.equal(report.version, "0.5.0-dev");
  const published = [];
  const submit = issues({ guildId: "g", channels: new Set(["c"]) }, async (_, { body }) => {
    published.push(JSON.parse(body));
    return Response.json({ url: `https://github.com/obliqueco/elaris/issues/${published.length}` }, { status: 201 });
  });
  const send = values => submit({
    guildId: "g", channelId: "c", commandName: "issue", user: { id: "member" }, isChatInputCommand: () => true,
    options: { getString: key => values[key] }, editReply() {},
    reply: async () => ({ resource: { message: { awaitMessageComponent: async () => ({ customId: "publish", update() {} }) } } }),
  });
  await send({ ...report, version: "v0.5.0 (dev)", os: "macos" });
  await send(report);
  await send({ ...report, title: "Different title for the same problem" });
  await send({ ...report, title: "Tab focus", description: "The tab loses focus when a window closes." });
  assert.deepEqual(published.map(({ os }) => os), ["macos", "linux", "linux"]);
  assert.ok(published.every(item => item.version === "0.5.0-dev" && item.public));
});

test("catch-up restores report details from the reporter alone, beyond the bare-ping window", async () => {
  const now = Date.now();
  const message = (id, user, content, age) => ({
    id, author: { id: user }, type: MessageType.Default, content, createdTimestamp: now - age,
    channelId: "c", guildId: "g", client: { user: { id: "aris" } }, mentions: { users: new Map() },
  });
  const reports = [];
  const send = chat({ guildId: "g", channels: new Set(["c"]), community: new Set(["c"]) },
    luna(async () => `ISSUE ${JSON.stringify({ ...fields, version: "0.4.0" })}`),
    async (_, report) => { reports.push(report); return { id: "preview" }; }, () => now);
  await send.catchUp([message("1", "sam", question, 7 * 60_000), message("2", "alex", "macOS 0.4.0", 60_000)], now);
  await send(message("3", "sam", "Aris file the same bug for Linux too", 0));
  assert.deepEqual(reports.map(({ os, version }) => [os, version]), [["linux", "0.5.0-dev"]]);
});
