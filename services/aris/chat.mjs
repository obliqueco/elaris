import { readFileSync } from "node:fs";
import { MessageFlags, MessageType, PermissionFlagsBits } from "discord.js";
import { about, capabilities, followUp, immediate } from "./actions.mjs";
import { sharedProposal } from "./draft.mjs";
import { place, readPost } from "./forum.mjs";
import { memberHistory, publicHistory, readBack } from "./history.mjs";
import { load, pictures } from "./images.mjs";
import { limits } from "./limits.mjs";
import { quietCommand, quietMode } from "./quiet.mjs";
import { voiceReplies } from "./voice.mjs";
import { outsideCode } from "./words.mjs";
import { currentIssueQuestion } from "./reports.mjs";

const minute = 60_000;
const working = { down: () => false, answered() {}, failed() {} };
const brief = { memory: 10 * minute, lines: 20, quote: 300, question: 1500, answer: 350, turns: 2, attention: 2 * minute };
const roomy = { memory: 60 * minute, lines: 60, quote: 1500, question: 4000, answer: 1900, turns: 10, attention: 5 * minute };
const recall = /\b(?:recap|summari[sz]\w*|summary|catch me up|read back|earlier|yesterday|last night|midnight|this morning|chat|channels?|(?<!voice )messages?|who said|what .{0,50}(?:said|say|find|found|reported|discussed|talked|asked))\b|<#\d+>/i;
const bare = /^aris[?.!]*$/i;
const newSubject = /\b(?:new (?:topic|question|subject)|different (?:topic|question|subject)|unrelated|changing (?:topics?|the subject)|forget (?:that|it)|never ?mind|ignore (?:that|my last))\b/i;
const noPicture = /^(?:(?:hey )?aris[,:! ]+)?(?:what|(?:there(?:['’]s| is) )?no|(?:i )?(?:didn['’]?t|did not|never) (?:send|post|attach|upload)(?: an?| any)?) (?:screenshot|image|picture|photo|attachment)(?: attached)?(?: (?:here|to this message|at all|this time))?(?:[?!. ]*$|[,;:]\s+)/i;
const zoomPicture = /^(?:(?:hey )?aris[,:! ]+)?(?:(?:can|could|would|will) you )?(?:please )?zoom (?:in|out)(?: (?:a bit|more|on (?:this|that|it)))?(?:,? please)?[?!. ]*$/i;
const aboutPicture = /\b(?:screenshot|image|picture|photo|attachment|look at|shown|see (?:this|that|it)|on the (?:left|right)|(?:left|right)(?: hand)? side|(?:top|bottom) (?:left|right)|circle[ds]?|highlighted|what(?:['’]s| is) (?:this|that)|(?:make|change|edit|explain|read|fix|crop|zoom|describe) (?:this|that|it)|what about (?:this|that))\b/i;
const roomQuestion = /\b(?:welcome|greet|react|who (?:said|asked|joined|posted)|what (?:did|does) \S+ (?:say|mean)|(?:this|the|recent) (?:chat|conversation|messages)|everyone|people here|recap|catch me up|summari[sz]\w*)\b/i;
const independent = /^(?:hey[ ,]+)?(?:aris[ ,:!]+)?(?:how (?:do|can|would) (?:i|you)|where (?:is|can i)|can you|tell me|what (?:is|are)|give me)\b/i;
const sorry = "I can’t answer right now.";
const topics = new RegExp(`elaris|ladybird|brows|\\btabs?\\b|\\bspaces?\\b|split|peek|bookmark|favou?rite|import|extension|shield|block|setting|` +
  `shortcut|sidebar|theme|dark mode|private|profile|histor|download|instal|updat|version|releas|crash|freez|slow|\\bbugs?\\b|issue|` +
  `error|broke|\\bhelp\\b|problem|stuck|\\bfix|\\bviews?\\b|password|passkey|login|sync|search|address bar|engine|zoom|scroll|button|menu|\\bicons?\\b|toolbar|window|keyboard|\\burls?\\b|` +
  `\\bvote\\b|arena|daily|\\brules?\\b|\\blimit|strict|\\bvoices\\b|\\busage\\b|(?:does|is|do)n['’]?t work|not working|linux|mac(?:os)?\\b|windows|\\barc\\b|chrome|firefox|website|\\bpages?\\b|video|#\\d+`, "i");
// Pictures have their own cap, so asking for one works even when small talk has run out.
const picture = /\b(?:draw|sketch|paint|illustrat\w*|generat\w*|pictures?|images?|photos?|drawings?|art|logos?|stickers?|wallpapers?)\b/i;

function shorten(text, limit) {
  if (text.length <= limit) return text;
  const start = text.slice(0, limit - 1).toWellFormed();
  const cut = `${start.replace(/\s+\S*$/, "").trimEnd()}…`;
  return cut.split("```").length % 2 ? cut : `${cut}\n\`\`\``;
}

// Names come from members, so keep them from looking like another line of the chat.
function named(member, user, ownerId) {
  const name = (member?.displayName ?? user.displayName ?? user.username ?? "Member")
    .replace(/[\n\r:()[\]#→]+/g, " ").replace(/\s+/g, " ").trim().slice(0, 32).toWellFormed() || "Member";
  if (user.id === ownerId) return `${name} (server owner)`;
  return /^aris$/i.test(name) ? `${name} (member)` : name;
}

export function link(text) {
  const linked = outsideCode(text, part => part.replace(/https?:\/\/[^\s)>]+|#(\d+)/g, (match, number) =>
    number ? `[#${number}](<https://github.com/obliqueco/elaris/issues/${number}>)` : match));
  return linked.length > 2000 ? text : linked;
}

export function chat(scope, ask, offer, now = Date.now, {
  usage = () => 0, account = () => "", draw, limit = limits(now), health = working, unsure = async () => {}, bad = async () => {}, greet = () => null, notes, request, voice = voiceReplies(now),
  silence = quietMode({ now }), route, issueStatus,
} = {}) {
  const sessions = new Map();
  const pending = new Map();
  const rooms = new Map();
  const reacted = new Map();
  const seen = new Set();
  const saving = new Map();
  const slowed = new Map();
  const excused = new Map();
  const paused = new Map();
  const spoke = new Map();
  let pausedUntil = 0;

  // Unpinged messages only make sense next to what others just said.
  function remember(channelId, line) {
    const { memory, quote, lines: count } = scope.open?.has(channelId) || scope.community?.has(channelId) ? roomy : brief;
    const lines = (rooms.get(channelId) ?? []).filter(({ time, id }) => now() - time < memory && (!id || id !== line.id));
    rooms.set(channelId, line.text || line.files.length ?
      [...lines, { ...line, text: shorten(line.text, quote) }].slice(-count) : lines);
    return lines;
  }

  function ours(message) {
    return place(scope, message) && !message.author.bot && !message.webhookId;
  }

  const eligible = message => ours(message) && [MessageType.Default, MessageType.Reply].includes(message.type);
  const joined = message => ours(message) && message.type === MessageType.UserJoin;

  async function join(message, quiet = false) {
    const { author, member, channelId, id, client } = message;
    remember(channelId, {
      time: message.createdTimestamp ?? now(), user: author.id, author: named(member, author), text: "(joined the server)", files: [], id,
    });
    const content = quiet ? null : greet(author.id);
    if (!content) return;
    const sent = await message.reply({ content, flags: MessageFlags.SuppressEmbeds });
    remember(channelId, { time: now(), user: client.user.id, author: "Aris", text: content, files: [], id: sent.id });
  }

  // Works out who a message is for and adds it to the channel's recent chat.
  function read(message) {
    const id = message.client.user.id;
    const ping = new RegExp(`<@!?${id}>`, "g");
    const reply = message.mentions.repliedUser?.id === id;
    const greeting = /^(\w+\W+)?aris\W*$/i.test(message.content);
    const direct = reply || greeting || message.mentions.users.has(id);
    const called = /\baris\b/i.test(message.content);
    const { users, members } = message.mentions;
    const text = message.content.replace(ping, "").replace(/<@!?(\d+)>/g, (_, other) => {
      const found = users?.get?.(other);
      return found ? `@${named(members?.get(other), found)}` : "[@]";
    }).replace(/<#(\d+)>/g, (_, other) => {
      const channel = message.guild?.channels?.cache?.get(other);
      const allowed = scope.channels.has(other) || scope.forums?.has(other);
      return allowed && memberHistory(channel, message) && (other === message.channelId || message.author.id === message.guild.ownerId ||
        !scope.open?.has(other) && publicHistory(channel, message.guild.roles?.everyone)) ? `#${channel.name}` : "[channel]";
    }).replace(/<@&\d+>/g, "[@&]").trim();
    const files = pictures(message);
    const user = message.author.id;
    const name = named(message.member, message.author, message.guild?.ownerId);
    const time = message.createdTimestamp ?? now();
    const replied = message.mentions.repliedUser;
    const to = replied && (replied.id === id ? "Aris" : named(members?.get(replied.id), replied, message.guild?.ownerId));
    const aimed = replied ? replied.id !== id : [...users?.keys() ?? []].some(other => other !== id);
    const previous = rooms.get(message.channelId)?.findLast(line => line.user === user && !line.aimed || line.toId === user);
    const visual = !text || bare.test(text) || aboutPicture.test(text) || zoomPicture.test(text);
    const newQuestion = previous?.files.length && !reply && independent.test(text) && !visual &&
      !/\b(?:it|that|this|those|these|them|same|too|again|also|above)\b/i.test(text);
    const fresh = newSubject.test(text) || noPicture.test(text) || !!newQuestion;
    const branch = message.type === MessageType.Reply && (!reply || message.reference?.messageId !== sessions.get(`${message.channelId}:${user}`)?.lastId);
    const lines = remember(message.channelId, { time, user, author: name, to, text, files, aimed, id: message.id, fresh, branch,
      replyTo: message.reference?.messageId });
    return { id, reply, direct, called, text, files, user, name, lines: lines.filter(line => canRead(message, line.sources)), fresh, branch, visual };
  }

  // Who an unpinged message is probably for: whoever this member last talked with, going by the last few minutes.
  // Someone new in a public channel may just need help, but contributors mostly talk to each other.
  function facing(lines, user, id, time, attention, open) {
    const joined = open || lines.some(line => line.user === user && time - line.time < 5 * minute);
    for (const line of lines.toReversed()) {
      if (time - line.time > 5 * minute) break;
      if (line.user === id) {
        if (line.toId === user && !line.overheard && time - line.time < attention) return { engaged: true };
      } else if (line.user !== user) return joined ? { others: line.author } : {};
      else if (line.aimed) return { others: "someone else" };
    }
    return {};
  }

  function converse(key, history, question, content, sent, support, size, sources) {
    const turns = [...history.slice(-size.turns), { role: "user", content: question }, { role: "assistant", content }];
    const expiry = sessions.get(key)?.expiry ?? setTimeout(() => sessions.delete(key), size.memory).unref();
    if (size === roomy) expiry.refresh();
    sessions.set(key, { turns, lastId: sent.id, support, expiry, sources });
  }

  function canRead(message, sources = []) {
    return sources.every(id => {
      const current = id === message.channelId;
      const live = message.guild?.channels?.cache?.get(id) ?? (current ? message.channel : undefined);
      return memberHistory(live, message) && (current || !scope.open?.has(id) && publicHistory(live, message.guild?.roles?.everyone));
    });
  }

  async function lookBack(message, text, proposal) {
    const nameOf = other => other.author.id === message.client.user.id ? "Aris" : named(other.member, other.author, message.guild?.ownerId);
    const others = proposal ? [] : [...message.guild?.channels?.cache?.values() ?? []].filter(({ id, name }) =>
      id !== message.channelId && scope.channels.has(id) &&
      (message.content.includes(`<#${id}>`) || /#|check|read|look|summar|recap|in |from /i.test(text) &&
        new RegExp(`(?<![\\w-])${RegExp.escape(name)}(?![\\w-])`, "i").test(text)));
    const readable = channel => canRead(message, [channel.id]);
    const requested = others.filter(channel => channel.messages?.fetch && readable(channel)).slice(0, 2);
    if (!others.length && (proposal || recall.test(text)) && readable(message.channel)) requested.push(message.channel);
    const deep = /since|midnight|last night|yesterday|summar|recap|catch me up/i.test(text);
    const parts = await Promise.all(requested.map(async channel => {
      const found = await readBack(channel, nameOf, {
        bot: message.client.user.id, before: channel === message.channel ? message.id : undefined,
        most: proposal ? 30 : deep ? 1000 : 300, room: proposal ? 16_000 : (deep ? 90_000 : 40_000) / requested.length,
      }).catch(error => {
        console.warn(`Couldn't read back. ${error.message}`);
        return "";
      });
      return found && readable(channel) ? { channel, text: `## ${channel === message.channel ? "This channel" : `#${channel.name}`}\n${found}` } : null;
    }));
    const used = parts.filter(Boolean);
    return { text: used.map(part => part.text).join("\n"), sources: used.map(part => part.channel.id) };
  }

  // While Codex is down, one member an hour in each channel hears why, rather than everyone who asks.
  async function excuse(message) {
    const { client, channelId, content, mentions } = message;
    const called = mentions.users.has(client.user.id) || mentions.repliedUser?.id === client.user.id || /\baris\b/i.test(content);
    if (!called || place(scope, message) === "forum" || now() - (excused.get(channelId) ?? -Infinity) < 60 * minute) return;
    excused.set(channelId, now());
    await message.reply(`${sorry} I’ll be back as soon as I can. For bugs and suggestions, use /issue.`);
  }

  // Aris stops answering people who keep pushing for small talk, with a 🚫 now and then so they know why.
  async function refuse(message, called) {
    if (!called) return;
    const { author: { id: user }, channelId, channel } = message;
    if (limit.refuse(user)) await message.react("🚫");
    if (!silence.active(channelId) && place(scope, message) === "channel" && limit.remind(user, channelId)) {
      await channel.send({ content: readFileSync(new URL("rules.md", import.meta.url), "utf8"), flags: MessageFlags.SuppressEmbeds });
    }
  }

  async function respond(message, catchingUp = false) {
    if (seen.has(message.id) || !eligible(message) && !joined(message)) return;
    const { channelId } = message;
    const until = silence.until(channelId);
    const command = !joined(message) && quietCommand(message);
    if (silence.active(channelId) || silence.active(channelId, message.createdTimestamp)) {
      if (message.id) seen.add(message.id);
      return;
    }
    if (command) {
      if (message.id) seen.add(message.id);
      if (command === "shush") silence.start(message);
      else paused.set(channelId, { until: now() + 30 * minute });
      if (!catchingUp) await message.react("🤐");
      return;
    }
    if (message.id) seen.add(message.id);
    if (joined(message)) return join(message);
    const { id, reply, direct, called, text, files, user, name, lines, fresh, branch, visual } = read(message);
    const inForum = place(scope, message) === "forum";
    const open = !!scope.open?.has(message.channelId);
    const community = inForum || !!scope.community?.has(channelId);
    const size = open || community ? roomy : brief;
    const poster = inForum && message.channel.ownerId === user;
    if (message.type === MessageType.Reply && !direct && !called) return;
    if (inForum && !poster && !direct && !called) return;
    const time = now();
    const overheard = !direct && !called && !inForum;
    const pause = paused.get(channelId);
    const hush = () => silence.until(channelId) !== until ||
      overheard && (paused.get(channelId) !== pause || now() < (pause?.until ?? -Infinity));
    if (hush()) return;
    if (!overheard && !inForum && pause) pause.until = -Infinity;
    const { others, engaged } = overheard ? facing(lines, user, id, time, size.attention, open) : {};
    const key = `${channelId}:${user}`;
    const before = pending.get(key);
    const extending = !fresh && (open || community) && overheard && before?.direct && !before.sending &&
      lines.at(-1)?.user === user && time - before.time < 15_000;
    const asker = lines.findLast(line => line.toId === user);
    const answering = extending || !fresh && overheard && !!asker?.asked && time - asker.time < 5 * minute &&
      !lines.some(line => line.user === user && line.aimed && line.time >= asker.time);
    const member = community && (direct || called || answering || engaged || inForum);
    const owner = user === message.guild?.ownerId;
    if (overheard && !files.length && !/[\p{L}\p{N}]/u.test(text)) return;
    const blank = !text && !(answering && files.length);
    if (!direct && !poster && !called && (blank || /<@|@everyone|@here/.test(message.content))) return;
    if (!direct) {
      const fragment = !called && !poster && !answering && !sessions.has(key) && !text.includes("?") && text.split(/\s+/).length < 3;
      if (fragment || !called && time < pausedUntil) return;
    }
    // Pinging Aris right after an unpinged message replaces it, so only the ping gets an answer.
    if (before && !poster && !answering && !direct && !called) return;
    const asked = text || lines.findLast(line => line.user === user && line.text)?.text || "";
    const onTopic = open || member || topics.test(asked) || files.length > 0 || answering || sessions.get(key)?.support;
    // Overhearing everything would use up the account, so unpinged messages only count if they could be about Elaris.
    const answered = lines.some(line => line.toId === user && time - line.time < size.attention);
    if (!direct && !called && !poster && !topics.test(text) && !(open && /\?|\bprs?\b|\bpull requests?\b/i.test(text)) && !answered && !answering) return;
    if (!onTopic && !picture.test(asked) && limit.chattedOut(user)) return refuse(message, direct || called);
    if (!onTopic && usage() >= 80) {
      if ((direct || called) && time - (saving.get(user) ?? -Infinity) > 6 * 60 * minute) {
        saving.set(user, time);
        await message.reply("I’m running low, so I’m saving what’s left for Elaris questions. Ask me one any time!");
      }
      return;
    }
    if (!open && !owner && limit.busy(user, member)) {
      if ((direct || called) && time - (slowed.get(user) ?? -Infinity) > minute) {
        slowed.set(user, time);
        await message.reply(member ? "Lots of requests right now. Try again in a minute." :
          "I can only answer so many messages. Try again later, or use /issue for bugs and suggestions.");
      }
      return;
    }
    if (!open && !owner) limit.asked(user, member);
    const down = health.down();
    const routed = route?.(message, catchingUp, hush, down);
    const record = (action, sent, content, checks) => {
      remember(channelId, { time: now(), user: id, author: "Aris", to: name, toId: user, text: content, files: [],
        id: sent.id, replyTo: message.id, action, checks });
      converse(key, [], text, content, sent, true, size);
    };
    if (routed) {
      const action = await routed;
      if (action && !hush()) record(action, action, action.detail, action.checks);
      return;
    }
    const addressed = direct || called || engaged || answering;
    const prior = reply && message.reference ? lines.find(line => line.id === message.reference.messageId && line.toId === user) : asker;
    const receipt = fresh ? undefined : followUp(text, prior?.action, time) ? prior : message.reference ? undefined :
      lines.findLast(line => line.toId === user && line.action && followUp(text, line.action, time, false));
    const lastAction = fresh ? undefined : (receipt ?? prior)?.action;
    const usageReport = open || owner ? account() : undefined;
    const used = usage();
    const draws = !inForum && !!draw && Number.isFinite(used) && used < 80;
    const tools = capabilities({
      down, owner, draws, web: ask.web, issues: !!offer, channels: !!route, speaks: !!voice && !inForum,
      remembers: !!notes, history: !inForum && !!message.channel?.messages?.fetch && memberHistory(message.channel, message),
    });
    const replacePrevious = () => {
      if (before && (extending || (poster || answering) && before.follows || direct && (!text || bare.test(text)))) before.replaced = true;
    };
    if (addressed && !catchingUp) {
      const why = followUp(text, receipt?.action, time);
      const clarification = !files.length && text.match(noPicture)?.[0] === text && /\b(?:screenshot|image|picture|photo|attachment)\b/i.test(prior?.text ?? "") ?
        "There’s no image attached to this message. I shouldn’t have assumed there was one." : undefined;
      let local = why ?? clarification ?? silence.recall?.(channelId, text) ?? immediate(text, usageReport) ?? about(text, tools, prior);
      const status = (local == null || currentIssueQuestion(text)) && issueStatus?.(message, text);
      if (status) local = await status;
      if (hush()) return;
      if (local?.report && offer) {
        replacePrevious();
        const action = { kind: "issue", detail: "I showed you a draft. It hasn’t been posted to GitHub." };
        const sent = await offer(message, local.report, { action });
        record(action, sent, action.detail);
        return;
      }
      if (typeof local === "string") {
        const sent = await message.reply({ content: link(local), flags: MessageFlags.SuppressEmbeds, allowedMentions: { parse: [], repliedUser: false } });
        record(why && !status ? lastAction : undefined, sent, local, status ? ["issue tracking records"] : why ? receipt.checks : []);
        return;
      }
    }
    if (down) {
      seen.delete(message.id);
      return excuse(message);
    }
    // People often add details in several messages. The newest one gets a single answer that covers them all.
    const follows = (poster || answering) && !direct && !called;
    replacePrevious();
    const turn = { direct: direct || called || answering, follows, time };
    pending.set(key, turn);
    let post;
    if (inForum) {
      try {
        post = await readPost(message, other => named(other.member, other.author, message.guild?.ownerId));
      } catch (error) {
        if (pending.get(key) === turn) pending.delete(key);
        throw error;
      }
      turn.direct ||= post.first;
    }
    // Discord hides the typing indicator after ten seconds.
    const type = () => !turn.replaced && !hush() && message.channel?.sendTyping().catch(() => {});
    const typing = turn.direct ? setInterval(type, 8000).unref() : undefined;
    if (turn.direct) type();
    try {
      const referenceId = message.reference?.messageId;
      const targeted = reply && referenceId && lines.find(line => line.user === id && line.id === referenceId);
      const personal = lines.filter(line => line.user === user && !line.aimed || line.toId === user);
      const boundary = personal.findLastIndex(line => line.fresh || line.branch);
      const thread = fresh || branch ? [] : personal.slice(Math.max(0, boundary));
      const root = branch ? targeted : thread[0]?.branch && personal.find(line => line.user === id && line.id === thread[0].replyTo);
      if (!fresh && root?.toId === user) {
        thread.unshift(root);
        const original = root.replyTo && personal.find(line => line.id === root.replyTo);
        if (original) thread.unshift(original);
      }
      const social = !fresh && !branch && (catchingUp || overheard && !answering && !engaged || roomQuestion.test(text) || text.includes("@"));
      const context = social ? lines : thread;
      const latest = new Map(context.map(line => [line.user, line]));
      const repeated = line => latest.get(line.user) === line && context.some(other => other !== line && other.user === line.user);
      let recent = context.map(line => `${line.author}${repeated(line) ? " (latest)" : ""}${line.to ? ` → ${line.to}` : ""}: ${line.text.replace(/\n/g, "\n  ")}${line.files.length && line.user !== id ? " [picture]" : ""}`).join("\n");
      if (recent.length > 16_000) recent = recent.slice(-16_000).replace(/^[^\n]*\n/, "");
      if (post) recent = post.recent;
      let shown = files;
      let shownAt = time;
      let reference;
      const referenced = () => {
        if (message.channel?.messages?.fetch && !canRead(message, [channelId])) return null;
        return reference ??= message.fetchReference?.().then(original =>
          original?.channelId && original.channelId !== channelId ? null : original).catch(() => null);
      };
      if (message.type === MessageType.Reply && !reply) {
        const original = await referenced();
        if (original?.content) recent += `\nThe message being replied to: ${shorten(original.content, 1500)}`;
        if (original && !fresh && !shown.length) shown = pictures(original);
      }
      const mine = thread.filter(line => line.user === user && time - line.time < 3 * minute);
      const told = reply ? targeted : thread.findLast(line => line.user === id);
      const last = lines.at(-1);
      const correction = !reply && last?.user === id && (!told || told === last) &&
        /^(?:aris[,:! ]+)?that(?:['’]s| is) (?:wrong|incorrect)[.!? ]*$/i.test(text);
      if (!shown.length && !fresh && (reply || correction || visual && (turn.direct || engaged) && message.type !== MessageType.Reply)) {
        const about = reply ? targeted : correction ? last : !text || bare.test(text) ? thread.at(-1) : thread.findLast(line => line.files.length);
        if (about && time - (about.shownAt ?? about.time) < 3 * minute) {
          shown = about.files;
          shownAt = about.shownAt ?? about.time;
        }
        if (reply && !shown.length) shown = pictures(await referenced() ?? {});
        if (!shown.length && post && !reply && visual) shown = post.files;
      }
      const kept = !files.length && (correction && last.toId !== user || targeted && targeted.toId !== user) ? [] : shown;
      const previous = mine.findLast(line => line.text && !bare.test(line.text) && !line.aimed);
      const prompt = bare.test(text) && previous && lines.indexOf(previous) > lines.indexOf(told) ? previous.text : text;
      const question = shorten(extending && before.question ? `${before.question}\n${text}` : prompt || (!message.reference && previous?.text) ||
        (shown.length ? "(They sent a picture without text. Help with what it shows.)" : recent ?
          "(They pinged you without text. Respond to the latest message in the recent chat.)" : "Hi Aris"), size.question);
      turn.question = question;
      const saved = sessions.get(key);
      const session = !fresh && !branch && canRead(message, saved?.sources) ? saved : undefined;
      let history = session?.turns ?? [];
      if (!fresh && reply && referenceId && branch) {
        const original = await referenced();
        const answer = original?.author?.id === id && original.content || targeted?.text;
        if (answer) history = [{ role: "assistant", content: shorten(answer, size.answer) }];
      }
      const mode = !catchingUp && !post ? voice?.mode(question) : undefined;
      const voiceMode = turn.direct && !open || mode === "requested" ? mode : undefined;
      let answer;
      const checks = [];
      const sources = [...new Set([session, ...context, targeted].flatMap(line => line?.sources ?? []))];
      const canShareHistory = () => canRead(message, sources);
      let images = [];
      try {
        const proposal = addressed && !question.includes("#") && sharedProposal(question);
        if (proposal && !fresh && saved?.sources?.length && !canRead(message, saved.sources)) {
          if (hush() || turn.replaced || sessions.get(key) !== saved) return;
          clearTimeout(saved.expiry);
          sessions.delete(key);
          await message.reply("I can’t reuse that history now. What should the feature do?");
          return;
        }
        const lookup = !post && (open || member) && !others && message.channel?.messages?.fetch &&
          (proposal || recall.test(question) && !/commits?|merged?|github/i.test(question) || /#|check|read|look|\bin |\bfrom /i.test(question));
        const past = lookup ? lookBack(message, question, proposal) : null;
        if (shown.length) images = await load(shown, request);
        const earlier = lookup ? await past : null;
        if (earlier) sources.push(...earlier.sources);
        if (turn.replaced || hush() || !canShareHistory()) return;
        if (earlier?.text) checks.push("permitted Discord history");
        if (post) checks.push("this forum thread");
        if (images.length) checks.push(`${images.length} attached image${images.length === 1 ? "" : "s"}${files.length ? "" : " from earlier"}`);
        answer = await ask({
          // What they told Aris before makes a message to someone else look like it carries on from that.
          direct, named: called, name, recent, history: others && !answering ? [] : history, question, images, remembered: notes?.recall(user), voiceMode, post, answering, open, member, others, engaged, past: earlier?.text ?? "",
          own: thread.filter(line => line.user === user).slice(-12).map(line => line.text),
          speaks: !!voice, lastVoice: spoke.get(message.channelId),
          learned: silence.memory(channelId),
          account: usageReport, action: lastAction, tools, checks,
          // Pictures use the account several times faster than words, so they stop first.
          draws,
          earlier: !files.length, attached: files.length, referenced: !!message.reference || !!correction,
        });
      } catch (error) {
        if (turn.replaced || hush()) return;
        console.warn(`Luna request failed. ${error.message}`);
        if (error.message.includes("usageLimitExceeded")) pausedUntil = time + 15 * minute;
        health.failed(error);
        if (health.down()) {
          // It's answered once Codex works again.
          seen.delete(message.id);
          return excuse(message);
        }
        if (turn.direct && !turn.replaced && !hush()) await message.reply(`${sorry} Please try again shortly.`);
        return;
      }
      health.answered();
      if (!answer || turn.replaced || hush() || !canShareHistory() || (!turn.direct && !post && pending.get(key) !== turn)) return;
      turn.sending = true;
      const speak = voiceMode && (answer.voice || (voiceMode === "requested" && (typeof answer === "string" || answer.unsure || answer.bad || answer.chat || answer.speaker)));
      const { speaker, language } = answer;
      if (answer.block) {
        if (open || member) return message.reply("I can’t help with that request.");
        limit.block(user);
        return refuse(message, direct || called);
      }
      if (answer.draw) {
        const wait = open ? 0 : limit.drawnOut(user);
        if (wait) {
          await message.reply(`You’ve had your two pictures for this hour. You can ask for another in ${wait} minute${wait === 1 ? "" : "s"}.`);
          return;
        }
        const giveBack = open ? undefined : limit.drew(user);
        let made;
        let problem = "I couldn’t make that one. OpenAI may have turned it down, so try describing it differently.";
        try {
          made = await draw(answer.draw, images);
        } catch (error) {
          console.warn(`Couldn't make a picture. ${error.message}`);
          giveBack?.();
          problem = error.message === "Already drawing" ? "I’m already making two pictures. Ask me again in a minute." :
            "Something went wrong while I was making that. Please try again shortly.";
        }
        if (hush() || !canShareHistory()) return;
        const sent = await message.reply(made ? { files: [{ attachment: made, name: "aris.png" }] } : { content: problem });
        const content = made ? `(You sent a picture you made: ${answer.draw})` : "(You couldn't make the picture they asked for.)";
        remember(message.channelId, { time: now(), user: id, author: "Aris", to: name, toId: user, text: content, files: pictures(sent), shownAt: now(), id: sent.id, sources });
        converse(key, history, question, content, sent, true, size, sources);
        return;
      }
      const chatting = !open && !member && (answer.chat || !onTopic);
      if (chatting && limit.chattedOut(user)) return refuse(message, direct || called);
      if (chatting) limit.chatted(user);
      if (answer.voice || answer.chat || answer.speaker && !answer.bad && !answer.unsure) answer = answer.text;
      if (answer.react && answer.to && turn.direct) {
        const who = answer.to.toLowerCase();
        const target = lines.findLast(line => line.id && line.author.toLowerCase().startsWith(who)) ??
          lines.findLast(line => line.id && line.author.toLowerCase().includes(who));
        if (target) await message.channel.messages.react(target.id, answer.react);
        else await message.reply("I can’t see a recent message from them.");
        return;
      }
      if (answer.react) {
        if (others || !direct && !called && time - (reacted.get(message.channelId) ?? -Infinity) < 5 * minute) return;
        reacted.set(message.channelId, time);
        await message.react(answer.react);
        return;
      }
      if (answer.remember || answer.forget) {
        if (!notes) return;
        const staff = message.member?.permissions.has(PermissionFlagsBits.ManageGuild) ?? false;
        answer = answer.remember ? notes.remember(user, staff, answer.remember) : notes.forget(user, staff, answer.forget);
      }
      if (answer.bad) {
        bad(message, reply ? message.reference?.messageId : (told ?? lines.findLast(line => line.user === id))?.id)
          .catch(error => console.warn(`Couldn't log a correction. ${error.message}`));
        if (!answer.report) answer = answer.text || "Sorry about that. I’ve flagged it for Theo.";
      }
      if (answer.unsure) {
        unsure(message, shown.length ? `${question} [picture]` : question, answer.text ?? answer.report?.title)
          .catch(error => console.warn(`Couldn't log a question. ${error.message}`));
        if (!answer.report) answer = answer.text;
        if (!answer) return;
      }
      const setup = answer.report?.os ? ` (${answer.report.os} ${answer.report.version})` : "";
      const content = answer.report ? `I showed you an issue draft to confirm: ${answer.report.title}${setup}.` :
        shorten(answer, open || member ? roomy.answer : brief.answer);
      const action = answer.report ? { kind: "issue", detail: "I showed you a draft. It hasn’t been posted to GitHub." } : undefined;
      let sent;
      if (answer.report) sent = await offer(message, answer.report, { action, allowed: canShareHistory });
      else {
        if (speak) sent = await voice.reply(message, content, voiceMode === "requested", speaker ?? spoke.get(message.channelId), language, () => hush() || !canShareHistory());
        if (hush() || !canShareHistory()) return;
        if (sent) spoke.set(message.channelId, speaker ?? spoke.get(message.channelId) ?? "Amelia");
        sent ??= await message.reply({ content: link(content), flags: MessageFlags.SuppressEmbeds });
      }
      remember(message.channelId, { time: now(), user: id, author: "Aris", to: name, toId: user, text: content, files: kept, shownAt, id: sent.id, replyTo: message.id,
        // Joining someone else's conversation by mistake mustn't make the next messages look like they're for Aris.
        overheard: !!others, asked: !others && !chatting && content.includes("?"), action, checks, sources,
      });
      converse(key, history, question, content, sent, !chatting, size, sources);
    } finally {
      clearInterval(typing);
      if (pending.get(key) === turn) pending.delete(key);
    }
  }

  // After a restart or a long disconnect, fills in the recent chat, then answers each member's last call to Aris
  // since it went offline, up to an hour ago.
  respond.catchUp = async (messages, offlineSince) => {
    const from = Math.max(offlineSince, now() - 60 * minute);
    const ordered = [...messages].sort((a, b) => a.createdTimestamp - b.createdTimestamp).filter(({ id }) => !seen.has(id));
    for (const message of ordered) {
      if (eligible(message) && message.createdTimestamp >= now() - 90 * minute && quietCommand(message) === "shush") silence.start(message);
    }
    const mine = ordered.filter(message => message.author.id === message.client.user.id);
    const answered = new Set(mine.filter(({ content }) => !content.startsWith(sorry)).map(message => message.reference?.messageId));
    const missed = new Map();
    for (const message of ordered) {
      if (!eligible(message)) continue;
      if (silence.active(message.channelId, message.createdTimestamp)) continue;
      const { users, repliedUser } = message.mentions;
      const id = message.client.user.id;
      if (!users.has(id) && repliedUser?.id !== id && !/\baris\b/i.test(message.content)) continue;
      if (answered.has(message.id) || message.reactions?.cache.some(reaction => reaction.me)) missed.delete(message.author.id);
      else if (message.createdTimestamp >= from) missed.set(message.author.id, message);
    }
    const waiting = new Set(missed.values());
    for (const message of ordered) {
      if (waiting.has(message)) {
        await respond(message, true);
        continue;
      }
      seen.add(message.id);
      if (joined(message)) await join(message, answered.has(message.id) || message.createdTimestamp < from ||
        silence.active(message.channelId, message.createdTimestamp));
      else if (eligible(message)) read(message);
      else if (mine.includes(message)) {
        const { repliedUser: other, members } = message.mentions;
        remember(message.channelId, {
          time: message.createdTimestamp, user: message.author.id, author: "Aris", text: message.content, files: pictures(message), id: message.id,
          to: other && named(members?.get(other.id), other, message.guild?.ownerId), toId: other?.id,
        });
      }
    }
  };
  return respond;
}
