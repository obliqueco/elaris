import assert from "node:assert/strict";
import { test } from "node:test";
import { MessageType, PermissionFlagsBits, PermissionsBitField } from "discord.js";
import { chat } from "./chat.mjs";
import { docs } from "./docs.mjs";
import { luna } from "./luna.mjs";
import { tracker } from "./tracker.mjs";
import { terms } from "./words.mjs";

const bot = { id: "123", bot: true };
const channels = new Set(["general", "off-topic", "staff", "restricted"]);
const open = new Set(["staff"]);
const scope = { guildId: "g", channels, open, community: channels.difference(open) };

function room(ask, options = {}) {
  const sent = [];
  const drafts = [];
  let id = 0;
  const send = chat(scope, ask, async (_, draft) => {
    drafts.push(draft);
    return { id: `draft-${id}` };
  }, Date.now, options);
  const say = (content, extra) => send({
    id: `${++id}`, type: MessageType.Default, content, guildId: "g", channelId: "general",
    author: { id: "sam", displayName: "Sam" }, guild: { ownerId: "theo" },
    client: { user: bot }, mentions: { users: new Map() },
    reply: async data => { sent.push(data.content ?? data); return { id: `r-${id}` }; },
    react: async emoji => sent.push(emoji), ...extra,
  });
  return { say, sent, drafts };
}

test("ordinary members have long answers and follow-ups without sharing the passive or small-talk quota", async () => {
  const asked = [];
  const answer = "Here’s how: ".repeat(65);
  const { say, sent } = room(async request => {
    asked.push(request);
    return request.member ? { chat: true, text: answer } : null;
  });
  for (let i = 0; i < 9; i++) await say(`A tab problem ${i}`);
  assert.equal(asked.length, 3);
  for (let i = 0; i < 10; i++) await say(`Aris tell me a joke ${i}`);
  assert.deepEqual(sent, Array(10).fill(answer));
  assert.equal(asked.at(-1).history.length, 12);
  assert.equal(asked.at(-1).history[0].content, "Aris tell me a joke 3");
  await say("and tell another");
  assert.equal(sent.at(-1), answer);
  assert.ok(asked.at(-1).engaged);
  await say("Aris what were we discussing?", { channelId: "off-topic" });
  assert.deepEqual(asked.at(-1).history, []);
  await say("Aris what were we discussing?", { author: { id: "another" } });
  assert.deepEqual(asked.at(-1).history, []);
});

test("addressed public requests get code and diffs, but greetings skip source, full tracker lists and Discord paging", async () => {
  const calls = [];
  const github = tracker(async () => Response.json([{ number: 22, title: "Something unrelated", state: "open" }]));
  await github.sync();
  const ask = luna(async request => { calls.push(request); return "ok"; }, github.search, {
    code: async () => "fn real_example() {}", project: async () => "Public conventions",
    diffs: async () => "Diff for #22",
  });
  const { say } = room(ask, { account: () => "PRIVATE USAGE" });
  const channel = { sendTyping: async () => {}, messages: { fetch: async () => assert.fail("unnecessary history") } };
  await say("Aris hello", { channel });
  assert.ok(calls[0].notes.length < 6000);
  assert.doesNotMatch(calls[0].notes, /unrelated|Public conventions|real_example|Diff for|PRIVATE USAGE/);
  assert.equal(calls[0].effort, "low");
  await say("Aris review PR #22 and check the source code", { channel });
  assert.match(calls[1].notes, /Public conventions[^]*Diff for #22[^]*fn real_example/);
  assert.doesNotMatch(calls[1].notes, /PRIVATE USAGE/);
  assert.doesNotMatch(calls[1].rules, /private contributors|350 characters|BLOCK/);
});

test("a typed bare Aris picks up the unanswered question, without cancelling a different channel", async () => {
  const first = Promise.withResolvers();
  const { say, sent } = room(async ({ question, member }) => {
    if (!member) return null;
    return question === "Aris help with this" ? first.promise : question;
  });
  const other = say("Aris help with this", { channelId: "off-topic" });
  await say("can i run linux workflows too?");
  await say("aris");
  first.resolve("Elsewhere");
  await other;
  assert.deepEqual(sent, ["can i run linux workflows too?", "Elsewhere"]);
});

test("an overlapping chat, a denial and a change of subject don't inherit a screenshot", async () => {
  const calls = [];
  const { say } = room(luna(async request => { calls.push(request); return "Reply"; }), {
    request: async () => new Response("pixels", { headers: { "content-type": "image/webp" } }),
  });
  const attachments = new Map([["a", { proxyURL: "https://media.discordapp.net/picture", contentType: "image/png", width: 4, height: 4 }]]);
  const other = { author: { id: "pat", displayName: "Pat" } };
  await say("Aris, what does this disk usage mean?", { attachments });
  await say("Aris, how do I open a new tab?", other);
  await say("what screenshot?", other);
  await say("there’s no image", other);
  await say("Aris, explain the button on the left");
  await say("Aris, unrelated question, how do I file a bug?");
  await say("Aris, what is this?");
  assert.deepEqual(calls.map(c => c.images.length), [1, 0, 0, 0, 1, 0, 0]);
  for (const i of [1, 2, 3, 5, 6]) {
    assert.doesNotMatch(calls[i].notes, /disk usage mean|\[picture\]/);
    assert.doesNotMatch(JSON.stringify(calls[i].history), /disk usage mean/);
    assert.match(calls[i].rules, /no image attached to the current message/);
  }
  assert.match(calls[4].rules, /this member's earlier conversation/);
});

test("replying to an older answer selects its original photo, not a more recent one", async () => {
  const calls = [];
  const { say } = room(async request => { calls.push(request); return `Answer ${calls.length}`; }, {
    request: async url => new Response(url.pathname, { headers: { "content-type": "image/webp" } }),
  });
  const picture = name => ({ attachments: new Map([["a", {
    proxyURL: `https://media.discordapp.net/${name}`, contentType: "image/png", width: 1, height: 1,
  }]]) });
  await say("Aris, what's this error?", picture("first"));
  await say("Aris, what about the toolbar?", picture("second"));
  await say("Explain that", { type: MessageType.Reply, reference: { messageId: "r-1" }, mentions: { repliedUser: bot, users: new Map() },
    fetchReference: async () => ({ author: bot, content: "Answer 1" }) });
  assert.notDeepEqual(calls[0].images, calls[1].images);
  assert.deepEqual(calls[2].images, calls[0].images);
  assert.deepEqual(calls[2].history, [{ role: "assistant", content: "Answer 1" }]);
  assert.doesNotMatch(calls[2].recent, /toolbar|Answer 2/);
  assert.deepEqual(calls[2].own, ["Aris, what's this error?"]);
  await say("Aris can you explain the button on the left?");
  assert.deepEqual(calls[3].images, calls[0].images);
  assert.doesNotMatch(calls[3].recent, /toolbar|Answer 2/);
  await say("Aris, how do I import bookmarks?");
  assert.deepEqual(calls[4].images, []);
  assert.deepEqual(calls[4].history, []);
  assert.doesNotMatch(calls[4].recent, /error|toolbar|button/);
});

test("short zoom requests and quoted errors keep the same member's screenshot until a real denial", async () => {
  const calls = [];
  const { say, sent } = room(async ({ images }) => {
    calls.push(images.length);
    return "The screenshot shows a warning.";
  }, { request: async () => new Response("pixels", { headers: { "content-type": "image/webp" } }) });
  const attachments = new Map([["a", { proxyURL: "https://media.discordapp.net/one", contentType: "image/png", width: 4, height: 4 }]]);
  await say("Aris, what does this screenshot show?", { attachments });
  await say("Aris can you zoom in?", { author: { id: "someone-else" } });
  await say("Aris can you zoom in?");
  await say('Aris, why does it say "no image found"?');
  assert.deepEqual(calls, [1, 0, 1, 1]);
  await say("Aris, there's no image attached.");
  assert.match(sent.at(-1), /no image attached to this message/);
  await say("Aris, what does this screenshot show?", { attachments });
  await say("Aris, there's no image attached to this message.");
  assert.match(sent.at(-1), /no image attached to this message/);
  await say("Aris zoom in");
  assert.equal(calls.at(-1), 0);
  await say("Aris, what does this screenshot show?", { attachments });
  await say("Aris, no screenshot this time, the error says disk full");
  assert.deepEqual(calls.slice(-2), [1, 0]);
  await say("Aris, what does this screenshot show?", { attachments });
  await say("Aris how do I zoom in on a page?");
  assert.deepEqual(calls.slice(-2), [1, 0]);
});

test("a different member can request a feature from the discussion above a reply to Aris", async () => {
  const proposal = "Let me bind extension commands like opening a vault to keyboard shortcuts.";
  const request = "whatever Alex told above bro\nits a feature request why do you need version just make the request";
  const suggestion = { kind: "suggestion", title: "Extension shortcuts", description: proposal };
  const previous = { id: "prompt", author: bot, content: "Which feature? What version and OS?", channelId: "general" };
  let allowed = true;
  let reads = 0;
  const channel = {
    id: "general", sendTyping: async () => {}, permissionsFor: () => ({ has: () => allowed }),
    messages: { fetch: async ({ limit, before }) => {
      reads++;
      assert.equal(limit, 30);
      assert.equal(before, "1");
      return [{ author: { id: "alex", displayName: "Alex" }, content: `${proposal} Linux 0.4.0`, createdTimestamp: Date.now() }];
    } },
  };
  const flags = [];
  const { say, drafts, sent } = room(luna(async ({ notes, history }) => {
    if (!allowed) {
      assert.ok(!notes.includes(proposal));
      assert.ok(!notes.includes(suggestion.title));
      assert.ok(!JSON.stringify(history).includes(suggestion.title));
      return "Which idea?";
    }
    assert.ok(notes.includes(`Alex: ${proposal}`));
    return `BAD ISSUE ${JSON.stringify({ ...suggestion, os: "linux", version: "0.4.0" })}`;
  }), { bad: async () => flags.push("bad") });
  const reply = { channel, type: MessageType.Reply, mentions: { users: new Map(), repliedUser: bot },
    reference: { messageId: "prompt" }, fetchReference: async () => previous };
  await say(request, reply);
  assert.deepEqual(drafts, [suggestion]);
  assert.deepEqual(flags, ["bad"]);
  allowed = false;
  await say("Aris draft that suggestion again", { channel });
  await say(request, { ...reply, author: { id: "someone-else" } });
  assert.equal(reads, 1);
  assert.match(sent[0], /can’t reuse that history/);
  assert.equal(sent[1], "Which idea?");
  assert.deepEqual(drafts, [suggestion]);
});

test("a multi-message report supersedes incomplete replies instead of dropping the OS and build", async () => {
  const pending = Promise.withResolvers();
  const { say, sent, drafts } = room(luna(() => pending.promise));
  const calls = [say("Aris make an issue in GitHub pls"), say("macOS"), say("v0.5.0 (dev)")];
  await say("Everything stutters on 120 Hz displays");
  pending.resolve("What OS?");
  await Promise.all(calls);
  assert.deepEqual(sent, []);
  assert.equal(drafts.length, 1);
  assert.equal(drafts[0].version, "0.5.0-dev");
  assert.equal(drafts[0].os, "macos");
  assert.match(drafts[0].description, /120 Hz/);
  await say("😭");
  assert.equal(drafts.length, 1);
});

test("members can read deep history on request, never another private channel, webhook or bot", async () => {
  const fetched = [];
  const channel = (id, visible = true) => ({
    id, name: id, sendTyping: async () => {},
    permissionsFor: () => new PermissionsBitField(visible ? [PermissionFlagsBits.ViewChannel, PermissionFlagsBits.ReadMessageHistory] : []),
    messages: { fetch: async ({ before }) => {
      fetched.push(id);
      const end = Number(before) > 1 ? Number(before) : 410;
      return Array.from({ length: Math.min(100, end) }, (_, i) => {
        const n = end - i - 1;
        return { id: String(n), author: { id: "sam", bot: n === 23 }, webhookId: n === 24 ? "hook" : undefined,
          content: `${id} event ${n}.`, createdTimestamp: n * 1000 };
      });
    } },
  });
  const general = channel("general");
  const guild = { roles: { everyone: {} }, channels: { cache: new Map([general, channel("off-topic"), channel("staff"), channel("restricted", false)]
    .map(c => [c.id, c])) } };
  const inputs = [];
  const { say } = room(async request => { inputs.push(request); return "ok"; });
  await say("Aris summarize this chat since midnight", { guild, channel: general });
  assert.match(inputs[0].past, /general event 0\.[^]*general event 409\./);
  assert.doesNotMatch(inputs[0].past, /general event 2[34]\./);
  await say("Aris check off-topic, staff and restricted too", { guild, channel: general });
  assert.match(inputs[1].past, /## #off-topic/);
  assert.deepEqual([...new Set(fetched)], ["general", "off-topic"]);
  const count = fetched.length;
  await say("Aris what was said in staff?", { guild, channel: general });
  assert.equal(inputs[2].past, "");
  assert.equal(fetched.length, count);
});

test("status questions avoid diffs and source while a follow-up review still reads them", async () => {
  const calls = [];
  const ask = luna(async request => { calls.push(request); return "ok"; }, () => "#22 PR, open: Bookmark import", {
    diffs: async () => "Huge PR diff", project: async () => "Project conventions",
  });
  const { say } = room(ask);
  await say("Aris how many PRs are open?");
  await say("Aris is PR 22 merged?");
  for (const { notes, effort } of calls) {
    assert.match(notes, /#22 PR, open/);
    assert.doesNotMatch(notes, /Huge PR diff|Project conventions/);
    assert.equal(effort, "low");
  }
  await say("Aris review it for me");
  assert.match(calls.at(-1).notes, /Huge PR diff/);
});

test("filler words don't retrieve unrelated staff corrections, docs or tracker entries", async () => {
  const github = tracker(async () => Response.json([{ number: 1, title: "Why is there a crash?", state: "open" }]));
  await github.sync();
  const pages = docs();
  for (const text of ["Aris why?", "Aris are you there?", "Hey Aris what about that?"]) {
    assert.deepEqual(terms(text), []);
    assert.equal(pages.search(text), "");
    assert.equal(github.search(text, { compact: true }), "");
  }
  assert.match(pages.search("Aris why can't I import bookmarks?"), /browser-import/);
});

test("a usage report is immediate for contributors and the owner without exposing account data to members", async () => {
  const usage = "Weekly limit: 5% used";
  const { say, sent } = room(luna(() => assert.fail("no model call")), { account: () => usage });
  await say("Aris usage report", { channelId: "staff" });
  await say("Aris, Codex usage?", { author: { id: "theo" } });
  await say("Aris usage report");
  assert.deepEqual(sent.slice(0, 2), [usage, usage]);
  assert.match(sent[2], /only Theo and contributors/i);
  assert.ok(!sent[2].includes(usage));
});

test("release questions use the versioned guide and docs, not the development README", async () => {
  let notes;
  const pages = { version: () => "4.2.1", search: () => "Tagged documentation" };
  const ask = luna(async request => { notes = request.notes; return "ok"; }, undefined, { pages });
  await ask({ question: "Aris is Reader View in the release?", history: [], member: true, named: true });
  assert.match(notes, /# Using Elaris[^]*# Release documentation for 4\.2\.1[^]*Tagged documentation/);
  assert.doesNotMatch(notes, /## What Elaris does|## Quick start from source/);
});

test("history lookup excludes channels with member-specific denials or restricted audiences", async () => {
  const fetched = [];
  const everyone = {};
  const channel = (id, denied = false) => ({
    id, name: id, sendTyping: async () => {},
    permissionsFor: who => new PermissionsBitField(denied && who === "sam" ? [] : [PermissionFlagsBits.ViewChannel, PermissionFlagsBits.ReadMessageHistory]),
    messages: { fetch: async () => {
      fetched.push(id);
      return [{ id: "1", author: { id: "other" }, content: "Restricted feedback", createdTimestamp: 1000 }];
    } },
  });
  const general = channel("general"), other = channel("off-topic", true), restricted = channel("restricted");
  restricted.permissionOverwrites = { cache: new Map([["role", { deny: new PermissionsBitField(PermissionFlagsBits.ViewChannel) }]]) };
  const guild = { roles: { everyone }, channels: { cache: new Map([general, other, restricted].map(c => [c.id, c])) } };
  const inputs = [];
  const { say } = room(async request => { inputs.push(request); return "ok"; });
  await say("Aris check off-topic and restricted too", { guild, channel: general });
  assert.deepEqual(fetched, []);
  assert.equal(inputs[0].past, "");
});

test("history permissions are rechecked before a model answer is sent", async () => {
  const started = Promise.withResolvers(), done = Promise.withResolvers();
  let revoked = false;
  const everyone = {};
  const other = {
    id: "off-topic", name: "off-topic",
    permissionsFor: who => new PermissionsBitField(revoked && who === "sam" ? [] : [PermissionFlagsBits.ViewChannel, PermissionFlagsBits.ReadMessageHistory]),
    messages: { fetch: async () => [{ id: "1", author: { id: "other" }, content: "Feedback", createdTimestamp: 1000 }] },
  };
  const general = { id: "general", name: "general", sendTyping: async () => {},
    messages: { fetch: async () => [] } };
  const guild = { roles: { everyone }, channels: { cache: new Map([general, other].map(c => [c.id, c])) } };
  const { say, sent } = room(async request => {
    assert.match(request.past, /Feedback/);
    started.resolve();
    return done.promise;
  });
  const pending = say("Aris check off-topic", { guild, channel: general });
  await started.promise;
  revoked = true;
  done.resolve("Feedback");
  await pending;
  assert.deepEqual(sent, []);
});

test("capability questions use actual tools, authority and availability, not the model", async () => {
  let down = false;
  const { say, sent } = room(luna(() => assert.fail("local question"), undefined, { web: async () => {} }), {
    route() {}, voice: null, health: { down: () => down },
  });
  await say("Aris can you actually file GitHub issues?");
  assert.match(sent.at(-1), /public GitHub issue.*confirming the preview/);
  await say("Aris what can you do?");
  assert.match(sent.at(-1), /live web.*Only the server owner/);
  assert.doesNotMatch(sent.at(-1), /voice notes|make pictures/);
  await say("Aris what tools do you have?", { author: { id: "theo" } });
  assert.match(sent.at(-1), /ping you.*triage public feedback/);
  down = true;
  await say("Aris what can you do?", { author: { id: "theo" } });
  assert.match(sent.at(-1), /offline.*isn’t available.*ping you/);
  assert.doesNotMatch(sent.at(-1), /triage public feedback/);
});

test("source receipts are per member, include successful lookups only and don't cause new searches", async () => {
  const calls = [];
  const ask = luna(async request => { calls.push(request); return "I reviewed the diff."; }, () => "#22 PR, open: Tabs", {
    diffs: async () => "## Pull request #22\nchanges", code: async () => { throw new Error("offline"); },
  });
  const { say, sent } = room(ask);
  await say("Aris, double-check the code for conflicting changes in PR #22");
  assert.equal(calls[0].effort, "high");
  await say("Aris what did you actually check?");
  assert.match(sent.at(-1), /GitHub issue and PR index.*public PR diffs.*No verified live web search/);
  assert.doesNotMatch(sent.at(-1), /public source on main/);
  await say("Aris what did you check?", { author: { id: "other" } });
  assert.match(sent.at(-1), /don’t have a record/);
  assert.equal(calls.length, 1);
});

test("a false action claim is replaced with what is known and disputed photos get a factual answer", async () => {
  const guesses = ["I’ve already filed your issue.", "I pinged you in contributors.", "I checked the web.", "The screenshot shows a disk."];
  const { say, sent } = room(luna(async () => guesses.shift()));
  await say("Aris, what about the thing we discussed?");
  assert.match(sent.at(-1), /don’t have a confirmed GitHub submission/);
  await say("Aris, how did that go?");
  assert.match(sent.at(-1), /don’t have a delivery confirmation/);
  await say("Aris, how did you find it?");
  assert.match(sent.at(-1), /haven’t verified/);
  await say("Aris, what about my computer?");
  await say("what screenshot?");
  assert.match(sent.at(-1), /no image attached to this message/);
});

test("current issue status supersedes an old submission receipt, but filing questions keep the receipt", async () => {
  let statusCalls = 0;
  const { say, sent } = room(async () => assert.fail("no model"), {
    route: message => /file a bug/.test(message.content) ? Promise.resolve({ id: "issue", kind: "issue", detail: "Filed: #22" }) : undefined,
    issueStatus: (_, text) => { statusCalls++; return /what happened/.test(text) ? Promise.resolve("#22 is closed.") : undefined; },
  });
  await say("Aris file a bug");
  await say("Aris did you file the issue?");
  assert.match(sent.at(-1), /Filed:/);
  assert.equal(statusCalls, 0);
  await say("Aris what happened to my issue?");
  assert.match(sent.at(-1), /is closed/);
  assert.equal(statusCalls, 1);
});

test("a code example is not mistaken for a claim that Aris took an action", async () => {
  const { say, sent } = room(luna(async () => 'Here is the example:\n```json\n{"message":"I checked the web."}\n```'));
  await say("Aris give me a JSON example");
  assert.match(sent.at(-1), /"message":"I checked the web."/);
});

test("the local draft supersedes an unfinished turn while the member adds the complete report", async () => {
  const pending = Promise.withResolvers();
  const { say, sent, drafts } = room(luna(() => pending.promise));
  const first = say("Aris, file a bug");
  await new Promise(setImmediate);
  await say("File a bug\nTabs freeze when closing a split\nmacOS\n0.5.0");
  assert.equal(drafts.length, 1);
  pending.resolve("Which OS?");
  await first;
  assert.deepEqual(sent, []);
});

test("an unconfirmed submission warning is not replaced with generic capability guidance", async () => {
  const ask = luna(async () => "I cannot file an issue.");
  const receipt = "I couldn’t confirm submission. Check GitHub before retrying.";
  const result = await ask({ history: [], question: "What happened?", action: { kind: "issue", detail: receipt }, tools: { issue: "I can draft an issue." } });
  assert.equal(result, receipt);
});
