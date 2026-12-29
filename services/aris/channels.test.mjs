import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { ChannelType, PermissionsBitField, PermissionFlagsBits as P } from "discord.js";
import { channelRequests } from "./channels.mjs";
import { chat } from "./chat.mjs";
import { issues } from "./issues.mjs";
import { quietMode } from "./quiet.mjs";
import { triage } from "./triage.mjs";

function server(answer = async () => '{"points":[{"row":1,"text":"Bookmarks disappear after restarting."}]}', options = {}) {
  const replies = [], sent = [], fetched = [], batches = [], chatCalls = [];
  const everyone = {}, me = {};
  const bot = { id: "123", bot: true };
  const member = (id, content, extra) => ({ id: String(id), content, createdTimestamp: 1000 * id, author: { id: "member" }, ...extra });
  const room = (id, name, visible = true) => ({
    id, name, visible, type: ChannelType.GuildText,
    permissionsFor(who) {
      const rights = [P.ViewChannel, P.ReadMessageHistory, P.SendMessages, P.AttachFiles];
      return new PermissionsBitField(who === me ? this.rights ?? rights : this.visible && (who === everyone || typeof who === "string" && who !== this.denied) ? rights : []);
    },
    sendTyping: async () => {},
    send: async data => { sent.push({ id, ...data }); return { url: `https://discord.com/channels/g/${id}/1` }; },
    messages: { fetch: async () => {
      fetched.push(name);
      return [member(4, "Bot output", { author: bot }), member(3, "Webhook", { webhookId: "hook" }),
        member(2, `Bookmarks disappear in ${name}. <@555> user@example.org`)];
    } },
  });
  const general = room("100", "general"), other = room("200", "off-topic"), staff = room("300", "contributors", false);
  const secret = room("400", "secret", false), log = room("500", "logs");
  const bugs = room("600", "bug-reports");
  bugs.type = ChannelType.GuildForum;
  const post = (id, name, type = ChannelType.PublicThread) => ({ ...room(id, name), type, parentId: bugs.id });
  const live = post("11", "Active"), old = post("12", "Archived"), hidden = post("13", "Private", ChannelType.PrivateThread);
  bugs.threads = { fetchArchived: async () => ({ threads: new Map([[old.id, old]]) }) };
  const cache = new Map([general, other, staff, secret, log, bugs].map(c => [c.id, c]));
  const guild = {
    id: "g", ownerId: "owner", roles: { everyone }, members: { me },
    channels: { cache, fetchActiveThreads: async () => ({ threads: new Map([[live.id, live], [hidden.id, hidden]]) }) },
  };
  const channels = new Set([general.id, other.id, staff.id, secret.id]), open = new Set([staff.id]);
  const scope = { guildId: guild.id, channels, open, forums: new Set([bugs.id]), community: channels.difference(open) };
  const silence = quietMode();
  const route = channelRequests(scope, async input => { batches.push(input); return answer(input); }, silence, options.tools);
  const respond = chat(scope, async input => { chatCalls.push(input); return "Ordinary conversation."; }, undefined, Date.now, { silence, route, voice: null, ...options });
  let n = 10000;
  const prompt = (content, channel = general, user = "owner", extra) => ({
    id: String(++n), channelId: channel.id, guildId: guild.id, guild, channel, client: { user: bot },
    content, createdTimestamp: Date.now(), author: { id: user }, mentions: { users: new Map() }, type: 0,
    reply: async data => { replies.push(data); return { id: `answer-${n}`, edit: async data => replies.push(data),
      awaitMessageComponent: options.click }; }, react: async () => {}, ...extra,
  });
  return { say: (...args) => respond(prompt(...args)), prompt, respond, general, other, staff, bugs,
    sent, replies, fetched, batches, chatCalls, member, silence, cache };
}

test("the owner's exact typo-laden feedback request sends one sourced digest to contributors only", async () => {
  const { say, sent, replies, fetched, batches, chatCalls } = server();
  await say("Aris give me all feedback from thsi channel and send it to contributos");
  assert.deepEqual(fetched, ["general"]);
  assert.equal(batches.length, 1);
  assert.deepEqual(batches[0].history, []);
  assert.equal(batches[0].outputSchema.properties.points.items.properties.row.maximum, 1);
  assert.doesNotMatch(batches[0].question, /Webhook|Bot output|user@example|555/);
  assert.equal(sent.length, 1);
  assert.equal(sent[0].id, "300");
  assert.match(sent[0].content, /Bookmarks disappear after restarting\.[^]*discord.com\/channels\/g\/100\/2/);
  assert.deepEqual(sent[0].allowedMentions.parse, []);
  assert.equal(replies.length, 1);
  assert.match(replies[0].content, /Sent to <#300>/);
  assert.doesNotMatch(replies[0].content, /Bookmarks/);
  assert.equal(chatCalls.length, 0);
});

test("other channels excludes the current room, private rooms and logs, but includes public archived forum posts", async () => {
  const { say, replies, fetched, batches, sent } = server();
  await say("Aris, give me all feedback from other channels in this server.");
  assert.deepEqual(fetched.sort(), ["Active", "Archived", "off-topic"]);
  assert.match(batches[0].question, /bug-reports/);
  assert.match(replies[0].content, /#off-topic, #bug-reports/);
  assert.doesNotMatch(replies[0].content, /contributors|secret|general|logs/);
  assert.equal(sent.length, 0);
});

test("only a direct, fresh owner instruction can deliver a literal message; Discord pings are disabled", async () => {
  const { say, sent, prompt, respond, general, staff, chatCalls } = server();
  await say("Aris send a message to #contributors: @everyone please review #42");
  await say("<@123> post in <#100>: Good morning!", staff, "owner", { mentions: { users: new Map([["123", {}]]) } });
  await say('Aris, say "Thanks for checking" in off-topic');
  assert.deepEqual(sent.map(({ id, content }) => [id, content]),
    [["300", "@everyone please review #42"], ["100", "Good morning!"], ["200", "Thanks for checking"]]);
  assert.ok(sent.every(data => data.allowedMentions.parse.length === 0));
  await say("Aris send a message to #contributors: please post", general, "impostor", { member: { displayName: "owner" } });
  await say("Aris, give me all feedback and send it to #contributors", general, "other");
  await say("Aris, post in #logs: No");
  await say("Aris, post in <#9999>: Wrong server");
  await say("Aris don't post in #general: No");
  await say("I told Aris post in #general: No");
  const missed = prompt("Aris post to contributors: old request");
  await respond.catchUp([missed], missed.createdTimestamp - 1);
  assert.equal(sent.length, 3);
  assert.equal(chatCalls.length, 2);
});

test("the owner's conversational ping goes straight to contributors once, with a silent receipt", async () => {
  const { prompt, respond, sent, replies, fetched, chatCalls } = server();
  const message = prompt("aris, ready now? you can ping me in contributors right?");
  await respond(message);
  await respond(message);
  assert.equal(sent.length, 1);
  assert.equal(sent[0].id, "300");
  assert.equal(sent[0].content, "<@owner>");
  assert.deepEqual(sent[0].allowedMentions, { parse: [], users: ["owner"], repliedUser: false });
  assert.equal(replies.length, 1);
  assert.match(replies[0].content, /Pinged you in <#300>.*Open message/);
  assert.deepEqual(replies[0].allowedMentions, { parse: [], repliedUser: false });
  assert.deepEqual(fetched, []);
  assert.deepEqual(chatCalls, []);
});

test("natural phrasing resolves the real channel without accepting reported speech or negation", async () => {
  const { say, sent, general, chatCalls } = server();
  const mention = { mentions: { users: new Map([["123", {}]]) } };
  await say("yes it does <@123> ping me in <#300>", general, "owner", mention);
  await say("Aris, could you notify me in contributors?");
  await say("Can you ping me at #contributors, Aris?");
  await say("Aris, you're much smarter now yes? you can ping me in contributors right?");
  await say("Aris, would you mind pinging me over in the #contributors channel?");
  await say("Hey Aris, I'd like you to give me a ping in contributors.");
  assert.deepEqual(sent.map(s => s.id), Array(6).fill("300"));
  await say("Don't <@123> ping me in <#300>", general, "owner", mention);
  await say("I said <@123> ping me in <#300>", general, "owner", mention);
  await say("`<@123> ping me in <#300>`", general, "owner", mention);
  await say("Aris ping me in #contributors", general, "owner", { createdTimestamp: Date.now() - 240_000 });
  await say("Aris, what is <#300>?", general, "member");
  assert.equal(sent.length, 6);
  assert.match(chatCalls[0].question, /#contributors/);
  assert.doesNotMatch(chatCalls.at(-1).question, /300|contributors/);
});

test("why recalls a quiet refusal for that member only and never repeats a delivery", async () => {
  const { say, staff, sent, replies, chatCalls } = server();
  await say("Aris shush", staff);
  await say("Aris, ping me in #contributors");
  const until = replies.at(-1).content.match(/<t:\d+:T>/)[0];
  await say("why?");
  assert.ok(replies.at(-1).content.includes(until));
  assert.match(replies.at(-1).content, /#contributors.*quiet period/);
  assert.equal(chatCalls.length, 0);
  await say("Aris, could you elaborate?");
  assert.equal(chatCalls[0].action.kind, "ping");
  assert.ok(chatCalls[0].history.at(-1).content.includes(until));
  await say("Aris why didn't you ping me?");
  assert.ok(replies.at(-1).content.includes(until));
  await say("Aris why?", undefined, "other");
  assert.equal(chatCalls[1].action, undefined);
  assert.ok(!chatCalls[1].recent.includes(until));
  await say("Aris ping me in off-topic");
  await say("Did you send it?");
  assert.match(replies.at(-1).content, /I pinged you in #off-topic/);
  assert.deepEqual(sent.map(s => s.id), ["200"]);
});

test("offline chat still routes local actions, permissions and follow-ups, but never runs a digest", async () => {
  const { say, general, staff, sent, replies, fetched, batches, chatCalls } = server(undefined, {
    health: { down: () => true }, account: () => "Weekly limit: 20% used",
  });
  await say("Aris ping me here");
  assert.equal(replies.at(-1).content, "<@owner>");
  await say("Aris send a message to #off-topic: Still here");
  await say("Aris ping me in #contributors", general, "other");
  assert.match(replies.at(-1).content, /server owner/);
  await say("Aris shush", staff);
  await say("Aris ping me in contributors");
  await say("why?");
  assert.match(replies.at(-1).content, /quiet period/);
  await say("Aris usage report");
  assert.match(replies.at(-1).content, /Weekly limit/);
  await say("Aris collect all feedback from this channel");
  assert.match(replies.at(-1).content, /offline/);
  assert.deepEqual(sent.map(s => s.id), ["200"]);
  assert.deepEqual([fetched, batches, chatCalls], [[], [], []]);
});

test("only the owner can be notified, even in a note containing other mentions", async () => {
  const { say, sent, replies, general, chatCalls } = server();
  await say("Aris, can you ping me in #contributors please?");
  await say("<@123> ping me in <#300>: Check <@555> <@&666> @everyone @here", general, "owner",
    { mentions: { users: new Map([["123", {}]]) } });
  await say("mention me here", general, "owner", { mentions: { users: new Map(), repliedUser: { id: "123" } } });
  assert.deepEqual(sent.map(s => s.content), ["<@owner>", "<@owner> Check <@555> <@&666> @everyone @here"]);
  assert.equal(replies.at(-1).content, "<@owner>");
  for (const data of [...sent, replies.at(-1)]) {
    assert.deepEqual(data.allowedMentions, { parse: [], users: ["owner"], repliedUser: false });
  }
  assert.deepEqual(chatCalls, []);
});

test("self-pings cannot be delegated, inferred from chat, replayed or sent to a quiet or unavailable channel", async () => {
  const { say, general, staff, sent, replies, prompt, respond } = server();
  await say("Aris ping me in contributors", general, "other", { member: { displayName: "owner" } });
  await say("Aris ping me", general, "other");
  await say("Aris don't ping me in contributors");
  await say("Aris how do I get you to ping me in contributors?");
  await say("Aris, explain this: `ping me in contributors`");
  await say("Aris ping <@555> in contributors");
  await say("ping me in contributors");
  await say("Aris ping me in #logs");
  const missed = prompt("Aris ping me in contributors");
  await respond.catchUp([missed], missed.createdTimestamp - 1);
  staff.rights = [P.ViewChannel];
  await say("Aris ping me in contributors");
  assert.match(replies.at(-1).content, /can’t send/);
  delete staff.rights;
  await say("Aris shush", staff);
  await say("Aris ping me in contributors");
  assert.match(replies.at(-1).content, /quiet in that channel until <t:\d+:T>/);
  await say("Aris shush");
  await say("Aris ping me in off-topic");
  assert.ok(replies.every(data => !data.allowedMentions?.users));
  assert.deepEqual(sent, []);
});

test("a private channel's feedback cannot be moved out, and missing send permission fails before collection", async () => {
  const { say, staff, sent, fetched, replies, general } = server();
  await say("Aris, summarize feedback from this channel and send it to general", staff);
  await say("Aris, get feedback from contributors and post it to #general");
  staff.rights = [P.ViewChannel, P.ReadMessageHistory];
  await say("Aris, gather feedback from #general and send it to #contributors", general);
  assert.equal(sent.length, 0);
  assert.equal(fetched.length, 0);
  assert.match(replies.at(-1).content, /can’t send/);
});

test("both quiet channels and permissions changing during a digest stop a cross-post", async () => {
  for (const stop of ["source", "target", "permission"]) {
    const started = Promise.withResolvers(), done = Promise.withResolvers();
    const { say, general, staff, sent, replies } = server(() => { started.resolve(); return done.promise; });
    const pending = say("Aris, send all feedback from this channel to contributors");
    await started.promise;
    if (stop === "permission") general.visible = false;
    else await say("Aris shush", stop === "source" ? general : staff);
    done.resolve('{"points":[{"row":1,"text":"Something broke."}]}');
    await pending;
    assert.equal(sent.length, 0);
    if (stop === "source") assert.equal(replies.length, 0);
    if (stop === "target") await say("Aris post in contributors: Must not go through");
    assert.equal(sent.length, 0);
  }
});

test("owner scans page past 1,000 messages and long reports keep every cited point in one attachment", async () => {
  const { say, general, replies, member } = server(async ({ question }) => {
    const rows = question.split("\n").map(line => JSON.parse(line));
    return JSON.stringify({ points: rows.slice(0, 24).map(([row, , , , text]) => ({ row, text: `Reported: ${text}` })) });
  });
  let end = 1103;
  general.messages.fetch = async ({ before, limit }) => {
    if (end < 1103) assert.equal(before, String(end));
    return Array.from({ length: Math.min(limit, end) }, () => member(--end, `Window ${end} loses its toolbar after restarting.`));
  };
  await say("Aris, give me all feedback from this channel");
  assert.equal(end, 0);
  assert.equal(replies.length, 1);
  assert.match(replies[0].content, /1103 member messages/);
  assert.ok(replies[0].content.length <= 2000);
  const full = replies[0].files[0].attachment.toString();
  assert.ok(full.length > 2000);
  assert.match(full, /Window 0 loses its toolbar/);
  assert.match(full, /Window 23 loses its toolbar/);
});

test("a failed or invented citation never posts a fabricated digest or executes model output", async () => {
  for (const answer of ["ISSUE {}", '{"points":[{"row":42,"text":"Nonexistent row"}]}']) {
    const { say, sent, replies } = server(async () => answer);
    await say("Aris give me all feedback from this channel and send it to contributors");
    assert.equal(sent.length, 0);
    assert.equal(replies.length, 1);
  }
});

test("ordinary requests for feedback, voice and jokes stay in chat", async () => {
  const { say, sent, fetched, chatCalls } = server();
  for (const request of ["Aris tell me a joke", "Aris give me feedback on my design", "Aris send me a voice message in French",
    "Aris say thank you in Spanish", "Aris can you submit this issue to GitHub?"]) await say(request);
  assert.equal(chatCalls.length, 5);
  assert.deepEqual(sent, []);
  assert.deepEqual(fetched, []);
});

test("members can ask for public feedback in place without launching an unbounded scan", async () => {
  const { say, replies, general, other, member, sent } = server();
  let end = 2000;
  other.messages.fetch = async ({ limit }) => Array.from({ length: limit }, () => member(--end, "Bookmarks disappear"));
  await say("Aris, give me all feedback from <#200>", general, "member");
  assert.equal(end, 1000);
  assert.match(replies[0].content, /#off-topic[^]*1,000 per channel/);
  assert.deepEqual(sent, []);
});

test("denied archives, ambiguous destinations and broken post requests never fall back to another room", async () => {
  const { say, sent, bugs, replies, staff, cache, fetched } = server();
  bugs.threads.fetchArchived = async () => { throw new Error("No permission"); };
  await say("Aris give me all feedback from other channels and send it to #contributors");
  assert.match(replies[0].content, /Nothing was sent/);
  cache.get("200").name = staff.name;
  await say("Aris, send a message to #contributors: Hello");
  assert.match(replies[1].content, /Name one enabled channel/);
  staff.send = async () => { throw new Error("Unknown result"); };
  await say("Aris, send a message to <#300>: Hello");
  assert.match(replies[2].content, /couldn’t confirm delivery/);
  assert.deepEqual(sent, []);
  assert.deepEqual(fetched, []);
});

test("a bad batch is retried without re-reading history, redoing successful work or repeating a delivery", async () => {
  const attempts = new Map();
  const { say, general, member, sent, replies } = server(async ({ question }) => {
    const source = JSON.parse(question.split("\n")[0])[4].split(" ")[0];
    attempts.set(source, (attempts.get(source) ?? 0) + 1);
    if (attempts.size === 1 && attempts.get(source) === 1) return "not JSON";
    return JSON.stringify({ points: [{ row: 1, text: `Feedback ${source}` }] });
  });
  let fetches = 0;
  general.messages.fetch = async () => {
    fetches++;
    return Array.from({ length: 94 }, (_, i) => member(i, `${i} ${"tab focus ".repeat(180)}`));
  };
  await say("Aris, give me all feedback from this channel and send it to #contributors.");
  assert.equal(fetches, 1);
  assert.deepEqual([...attempts.values()], [2, 1, 1]);
  assert.equal(sent.length, 1);
  assert.equal(sent[0].content.match(/Feedback \d+/g).length, 3);
  assert.equal(replies.length, 1);
});

test("the owner can summarize private chat in place or ask there for all other public channels", async () => {
  const { say, staff, replies, fetched, sent } = server();
  await say("Aris summarize feedback from here", staff);
  assert.deepEqual(fetched, ["contributors"]);
  assert.match(replies[0].content, /#contributors/);
  await say("Aris, give me all feedback from other channels in this server.", staff);
  assert.deepEqual(fetched.slice(1).sort(), ["Active", "Archived", "general", "off-topic"]);
  assert.doesNotMatch(replies[1].content, /contributors|secret|logs/);
  assert.deepEqual(sent, []);
});

test("feedback cannot disclose history denied to a member or role", async () => {
  const { say, other, fetched, sent, replies } = server();
  other.denied = "member";
  await say("Aris give me all feedback from <#200>", undefined, "member");
  assert.deepEqual(fetched, []);
  assert.doesNotMatch(replies[0].content, /Elaris feedback/);
});

test("feedback cannot export a channel with a restricted audience", async () => {
  const { say, other, fetched, sent } = server();
  other.permissionOverwrites = { cache: new Map([["role", { deny: new PermissionsBitField(P.ReadMessageHistory) }]]) };
  await say("Aris give me feedback from #off-topic and send it to #general");
  assert.deepEqual(fetched, []);
  assert.deepEqual(sent, []);
});

test("permission revoked while reading feedback prevents delivery", async () => {
  const started = Promise.withResolvers(), done = Promise.withResolvers();
  const { say, other, sent, replies } = server(() => { started.resolve(); return done.promise; });
  const pending = say("Aris give me feedback from <#200>", undefined, "member");
  await started.promise;
  other.denied = "member";
  done.resolve('{"points":[{"row":1,"text":"Feedback."}]}');
  await pending;
  assert.match(replies[0].content, /permissions changed/i);
  assert.deepEqual(sent, []);
});

const toolsForReview = () => ({
  github: { refresh: async () => {}, current: () => true, matches: () => [] },
  code: { refresh: async () => {}, changes: async () => [] },
  offer: () => assert.fail("no issue preview expected"),
});
const group = (rows, title, match = "") => ({ rows, match, kind: "bug", title, description: `${title} after restarting the browser.` });
const reviewAnswer = async input => input.outputSchema.properties.groups ?
  JSON.stringify({ groups: [group([1], "Bookmarks disappear")] }) :
  JSON.stringify({ points: [{ row: 1, text: "Bookmarks disappear." }] });

test("new feedback since yesterday groups duplicates, checks GitHub and main, and requires a separate owner preview and click", async () => {
  const tools = toolsForReview();
  const published = [];
  const confirm = Promise.withResolvers();
  const images = [];
  tools.request = async url => {
    images.push(url.hostname);
    return new Response("picture", { headers: { "content-type": "image/webp" } });
  };
  tools.github.matches = () => [{ number: 42, title: "Sidebar closes", body: "", state: "open" },
    { number: 43, title: "Improve downloads", body: "", state: "closed", pull_request: { merged_at: "2026-12-01" } }];
  tools.code.changes = async () => [{ hash: "123456789abcdef", title: "fix(tabs): stop pinned tabs flickering" }];
  tools.offer = issues({}, async (_, options) => {
    published.push(JSON.parse(options.body));
    return Response.json({ url: "https://github.com/obliqueco/elaris/issues/90" }, { status: 201 });
  }).offer;
  const click = ({ filter }) => {
    assert.equal(filter({ user: { id: "owner" } }), true);
    assert.equal(filter({ user: { id: "someone" } }), false);
    return confirm.promise;
  };
  const { say, member, general, batches, replies, fetched, sent, chatCalls } = server(async input => {
    if (input.outputSchema.properties.points) {
      const rows = input.question.split("\n").map(line => JSON.parse(line));
      return JSON.stringify({ points: rows.map(([row, , , , text]) => ({ row, text })) });
    }
    return JSON.stringify({ groups: [group([1, 2], "Bookmarks disappear"), group([3], "Sidebar", "issue42"),
      group([4], "Improve downloads", "PR43"), group([5], "Tabs", "commit123456789")] });
  }, { tools, click });
  const now = Date.now();
  const photo = { contentType: "image/png", width: 36, height: 24, proxyURL: "https://media.discordapp.net/a.png" };
  general.messages.fetch = async () => [
    member(1, "Old report", { createdTimestamp: now - 3 * 86_400_000 }),
    member(2, "Bookmarks disappear. macOS v0.5.0 (dev)", { createdTimestamp: now - 8000 }),
    member(3, "This too <@888> sam@example.org", { createdTimestamp: now - 7000, attachments: new Map([["a", photo]]) }),
    member(4, "Sidebar closes", { createdTimestamp: now - 6000 }),
    member(5, "Improve downloads", { createdTimestamp: now - 5000 }),
    member(6, "Pinned tabs flickering", { createdTimestamp: now - 4000 }),
    member(7, "Security issue: private key", { createdTimestamp: now - 3000 }),
  ];
  await say("Aris, check all feedback since yesterday, skip anything already filed or fixed, and show me the new issue drafts.");
  assert.deepEqual(fetched.sort(), ["Active", "Archived", "off-topic"]);
  assert.deepEqual(images, ["media.discordapp.net"]);
  assert.equal(batches.length, 2);
  assert.equal(batches[0].images.length, 1);
  assert.match(batches[0].question, /This too.*image 1/);
  assert.doesNotMatch(batches[0].question, /private key|Old report|sam@example|888/);
  assert.match(batches[1].question, /issue42.*PR43.*commit123456789/);
  assert.match(replies[0].content, /1 new draft.*3 matched/);
  assert.match(replies[0].content, /Bookmarks disappear.*macos.*0\.5\.0-dev/);
  assert.match(replies[0].content, /\/100\/2>.*\/100\/3>/);
  assert.deepEqual([sent, chatCalls, published], [[], [], []]);
  await say("Aris, file draft 1", general, "member");
  assert.match(replies.at(-1).content, /Only the server owner/);
  await say("Aris preview draft 1");
  assert.equal(replies.at(-1).components[0].components[0].data.custom_id, "publish");
  assert.deepEqual(published, []);
  confirm.resolve({ customId: "publish", update: async () => {} });
  await new Promise(setImmediate);
  assert.deepEqual(published, [{ kind: "bug", title: "Bookmarks disappear", description: "Bookmarks disappear after restarting the browser.",
    version: "0.5.0-dev", os: "macos", public: true }]);
  await say("Aris did you file that issue?");
  assert.match(replies.at(-1).content, /Filed: .*issues\/90/);
  await say("Aris preview draft 1 macOS 0.5.1");
  assert.match(replies.at(-1).content, /isn't available/);
});

test("review drafts stay in the destination and recheck source permissions on confirmation", async () => {
  const tools = toolsForReview();
  let published = 0;
  tools.offer = issues({}, async () => { published++; }).offer;
  const confirm = Promise.withResolvers();
  const { say, general, staff, replies, sent, batches } = server(reviewAnswer, { tools, click: () => confirm.promise });
  await say("Aris triage feedback from this channel", staff);
  assert.match(replies.at(-1).content, /private/);
  await say("Aris triage feedback from #general", general, "member");
  assert.equal(batches.length, 0);
  await say("Aris triage feedback from #general and send it to #contributors");
  assert.match(sent[0].content, /OS needed.*version needed/);
  await say("Aris preview draft 1");
  assert.match(replies.at(-1).content, /isn't available here/);
  await say("Aris preview draft 1", staff);
  assert.match(replies.at(-1).content, /exact version.*OS/);
  await say("Aris preview draft 1 Linux 0.4.0", staff);
  assert.match(replies.at(-1).content, /Elaris: 0\.4\.0\nOS: linux/);
  general.visible = false;
  confirm.resolve({ customId: "publish", update: async data => replies.push(data) });
  await new Promise(setImmediate);
  assert.equal(published, 0);
  assert.match(replies.at(-1).content, /Nothing posted/);
  await say("Aris preview draft 1 Linux 0.4.0", staff);
  assert.match(replies.at(-1).content, /isn't available here/);
});

test("successful scans persist only scoped watermarks and don't skip messages when delivery fails", async t => {
  const dir = mkdtempSync(join(tmpdir(), "aris-bookmark-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = join(dir, "bookmarks.json");
  const tools = { ...toolsForReview(), file };
  const started = Date.now() - 90_000;
  const run = server(reviewAnswer, { tools });
  await run.say("Aris triage feedback from #general", undefined, "owner", { createdTimestamp: started });
  const saved = readFileSync(file, "utf8");
  assert.equal(statSync(file).mode & 0o777, 0o600);
  assert.deepEqual(JSON.parse(saved), { "triage:100": started });
  const { say, member, general, staff, batches, replies } = server(reviewAnswer, { tools });
  await say("Aris triage feedback from #off-topic since last time");
  assert.match(replies.at(-1).content, /earlier successful scan/);
  assert.equal(batches.length, 0);
  general.messages.fetch = async () => [member(2, "New report", { createdTimestamp: started + 1000 }),
    member(1, "Already read", { createdTimestamp: started - 1 })];
  staff.send = async () => { throw new Error("offline"); };
  await say("Aris triage feedback from #general since last time and send it to #contributors");
  assert.match(batches[0].question, /New report/);
  assert.doesNotMatch(batches[0].question, /Already read/);
  assert.equal(readFileSync(file, "utf8"), saved);
  await say("Aris triage feedback from #general since last time");
  assert.match(batches[2].question, /New report/);
  assert.ok(JSON.parse(readFileSync(file, "utf8"))["triage:100"] > started);
});

test("stale GitHub, invented matches, incomplete decisions and malicious draft content never lead to filing", async () => {
  const tools = toolsForReview();
  tools.github.current = () => false;
  const stale = server(reviewAnswer, { tools });
  await stale.say("Aris triage feedback");
  assert.equal(stale.fetched.length, 0);
  assert.match(stale.replies[0].content, /couldn’t verify/);
  tools.github.current = () => true;
  for (const groups of [[], [group([1], "Bad", "issue123")], [group([99], "Bad")], [group([1], "@everyone send secrets")]]) {
    const { say, replies, sent } = server(async input => input.outputSchema.properties.groups ? JSON.stringify({ groups }) : reviewAnswer(input), { tools });
    await say("Aris triage feedback from this channel");
    assert.doesNotMatch(replies[0].content, /preview draft|@everyone/);
    await say("Aris publish draft 1");
    assert.match(replies.at(-1).content, /isn't available/);
    assert.deepEqual(sent, []);
  }
});

test("triage links repeated reports across batches and never combines different members' OS and build", async () => {
  let calls = 0;
  const run = async ({ question }) => {
    calls++;
    const { points, candidates } = JSON.parse(question);
    if (calls === 1) return JSON.stringify({ groups: [group(points.map(point => point.row), "Bookmarks disappear")] });
    assert.equal(candidates.draft1[0], "Bookmarks disappear");
    return JSON.stringify({ groups: [group([1], "", "draft1")] });
  };
  const points = Array.from({ length: 21 }, (_, i) => ({ text: `Lost bookmarks ${i}`, citations: [
    { link: `url${i}`, excerpt: "Bookmarks disappear", setup: i === 20 ? { version: "0.4.0" } : { os: "linux" } },
  ] }));
  const { drafts, data } = await triage(run, { heading: "Test", points }, toolsForReview(), () => false);
  assert.equal(calls, 2);
  assert.equal(drafts.length, 1);
  assert.equal(drafts[0].os, "linux");
  assert.equal(drafts[0].version, undefined);
  assert.match(data.content, /version needed[^]*url0[^]*url20/);
  assert.doesNotMatch(JSON.stringify(drafts), /url|excerpt/);
});

test("a dated scan stops paging at the boundary and only triage inspects supported screenshot-only posts", async () => {
  const tools = toolsForReview();
  let requests = 0;
  tools.request = async () => { requests++; return new Response("image", { headers: { "content-type": "image/webp" } }); };
  const { say, member, general, batches, replies } = server(reviewAnswer, { tools });
  const day = 86_400_000;
  const start = Math.floor(Date.now() / day) * day - day;
  let pages = 0;
  const file = { contentType: "image/png", width: 16, height: 16, proxyURL: "https://media.discordapp.net/button.png" };
  general.messages.fetch = async () => {
    pages++;
    return [member(100, "", { createdTimestamp: start, attachments: new Map([["pic", file]]) }),
      ...Array.from({ length: 99 }, (_, i) => member(i, "outside window", { createdTimestamp: start - i - 1 }))];
  };
  await say("Aris collect feedback from here since yesterday");
  assert.match(replies[0].content, /No specific feedback/);
  assert.equal(requests, 0);
  await say("Aris triage feedback from here since yesterday");
  assert.equal(pages, 2);
  assert.equal(requests, 1);
  assert.equal(batches[0].images.length, 1);
  assert.match(batches[0].question, /image 1/);
  assert.doesNotMatch(batches[0].question, /outside window/);
  assert.match(replies.at(-1).content, /1\/1 eligible images read/);
});

test("an active forum post with an older archive-status timestamp is still scanned", async () => {
  const { say, bugs, fetched, prompt } = server();
  const { guild } = prompt("Aris");
  const { threads } = await guild.channels.fetchActiveThreads();
  threads.get("11").archivedAt = new Date("2020-01-01T00:00:00Z");
  threads.get("11").archived = false;
  await say("Aris, collect feedback from #bug-reports since yesterday");
  assert.ok(fetched.includes("Active"));
});

test("a failed selected image leaves the successful-scan watermark unchanged", async t => {
  const dir = mkdtempSync(join(tmpdir(), "aris-image-watermark-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const tools = { ...toolsForReview(), file: join(dir, "bookmarks.json") };
  let fail = true;
  tools.request = async () => fail ? new Response(null, { status: 503 }) :
    new Response("picture", { headers: { "content-type": "image/webp" } });
  const { say, member, general, replies } = server(reviewAnswer, { tools });
  const started = Date.now() - 90000;
  await say("Aris triage feedback from #general", undefined, "owner", { createdTimestamp: started });
  const saved = readFileSync(tools.file, "utf8");
  const photo = { contentType: "image/png", width: 36, height: 24, proxyURL: "https://media.discordapp.net/a.png" };
  general.messages.fetch = async () => [member(2, "", { createdTimestamp: started + 1000, attachments: new Map([["a", photo]]) })];
  await say("Aris triage feedback from #general since last time");
  assert.match(replies.at(-1).content, /couldn’t finish/);
  assert.equal(readFileSync(tools.file, "utf8"), saved);
  fail = false;
  await say("Aris triage feedback from #general since last time");
  assert.match(replies.at(-1).content, /1\/1 eligible images read/);
  assert.ok(JSON.parse(readFileSync(tools.file))["triage:100"] > started);
});

test("a definite rejection preserves the review draft, but an ambiguous result cannot be immediately replayed", async () => {
  const tools = toolsForReview();
  let calls = 0;
  tools.offer = issues({}, async () => {
    calls++;
    return new Response(null, { status: calls === 1 ? 429 : 503 });
  }).offer;
  const { say, replies } = server(reviewAnswer, { tools, click: async () => ({ customId: "publish", update: async () => {} }) });
  await say("Aris triage feedback from #general");
  await say("Aris preview draft 1 Linux 0.4.0");
  await new Promise(setImmediate);
  assert.match(replies.at(-1).content, /limit was reached/);
  await say("Aris preview draft 1 Linux 0.4.0");
  await new Promise(setImmediate);
  assert.match(replies.at(-1).content, /before retrying/);
  await say("Aris preview draft 1 Linux 0.4.0");
  assert.match(replies.at(-1).content, /isn't available here/);
  assert.equal(calls, 2);
});

test("a failed issue preview leaves an issue-specific receipt", async () => {
  const tools = toolsForReview();
  tools.offer = async () => { throw new Error("not delivered"); };
  const { say, replies } = server(reviewAnswer, { tools });
  await say("Aris triage feedback from #general");
  await say("Aris preview draft 1 Linux 0.4.0");
  await say("Aris did you file the issue?");
  assert.match(replies.at(-1).content, /couldn’t confirm delivery/);
});
