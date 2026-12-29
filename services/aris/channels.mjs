import { MessageFlags, PermissionFlagsBits as P } from "discord.js";
import { draft } from "./draft.mjs";
import { feedback } from "./feedback.mjs";
import { gameStore } from "./game-store.mjs";
import { memberHistory, publicHistory } from "./history.mjs";
import { triage } from "./triage.mjs";

const safe = { allowedMentions: { parse: [], repliedUser: false }, flags: MessageFlags.SuppressEmbeds };
const help = "Name one enabled channel, e.g. `Aris, send a message to #general: Hello`.";
const permission = "Only the server owner can ask me to post in another channel.";
const sourceHelp = "Ask for feedback from this channel, a public help channel or other channels in this server.";

function addressedRequest(message) {
  const bot = message.client.user.id;
  const text = message.content.trim();
  const name = `(?:aris\\b|<@!?${bot}>)`;
  const start = new RegExp(`^(?:(?:hey|hi|ok(?:ay)?|well|yes(?: it does)?|yeah|yep|so|then|thanks|actually|please|alright)[ ,!:]+){0,3}${name}[\\s,:!]*`, "i");
  let addressed = text.replace(start, "");
  if (addressed === text && message.mentions.repliedUser?.id !== bot) {
    addressed = text.replace(new RegExp(`[, ]+${name}[?!\\.]*$`, "i"), "");
    if (addressed === text || !/^(?:(?:can|could|would) you |please |pls )/i.test(addressed)) return;
  }
  return addressed.replace(/^(?:(?:can|could|would|will) you |please |pls |just |go ahead and |i(?:['’]d like| need| want) you to )+/i, "")
    .replace(/^mind (?:pinging|mentioning|tagging|notifying) me\b/i, "ping me")
    .replace(/^(?:send|give) me a ping\b/i, "ping me");
}

function instruction(message) {
  const request = addressedRequest(message);
  if (!request) return;
  const preview = request.match(/^(?:preview|review|open|show(?: me)?|file|post|publish) (?:issue )?draft #?(\d+)\b(.*)$/i);
  if (preview) return { preview: Number(preview[1]), details: preview[2] };
  const digest = request.match(/^(give me|show me|get(?: me)?|list|check|triage|collect|gather|find|recap|summari[sz]e|compile|send(?: me)?|post|forward|share)\s+(?:all\s+)?(?:the\s+)?(?:new\s+)?(?:(?:user|member|community|elaris)\s+)?feedback\b(.*)$/i);
  if (digest) {
    let rest = digest[2].trim().replace(/[.!?]+$/, "").replace(/,? (?:please|pls)$/i, "");
    const send = rest.match(/(?:^|[, ]+)(?:and )?(?:then )?(?:send|post|forward|share)(?: (?:it|that|this|them|the (?:feedback|summary|drafts)))? (?:to|in|into) (\S+)$/i) ??
      (/^(send|post|forward|share)$/i.test(digest[1]) && rest.match(/(?:^|\s+)to (\S+)$/i));
    if (send) rest = rest.slice(0, send.index).trim();
    const range = rest.match(/\bsince (yesterday|today|midnight|last time|the last (?:report|scan)|\d{4}-\d\d-\d\d)\b/i);
    if (range) rest = rest.replace(range[0], "").trim();
    const filter = rest.match(/(?:^|[ ,]+)(?:and )?(?:skip|exclude|ignore|leave out) (?:anything |everything |issues? )?(?:that(?:['’]s| is) )?(?:already )?(?:filed|tracked|reported|fixed)(?: (?:or|and) (?:already )?(?:filed|tracked|reported|fixed))?\b/i);
    if (filter) rest = rest.replace(filter[0], "").trim();
    const drafts = rest.match(/(?:^|[ ,]+)(?:and )?(?:then )?(?:(?:show|give) me|prepare|make|create|write) (?:the )?(?:new )?(?:issue )?drafts?$/i);
    if (drafts) rest = rest.slice(0, drafts.index).trim();
    const review = /^triage$/i.test(digest[1]) || !!filter || !!drafts;
    if (!send && rest && !/^(?:from |in |across |here$)/i.test(rest)) return;
    const from = rest.toLowerCase().replace(/^(?:from|in|across|for) (?:the )?/, "");
    return { from: from || (review ? "all channels" : "here"), to: send?.[1], review, range: range?.[1]?.toLowerCase() };
  }
  if (/^(?:tell|send|say) (?:me|us)\b/i.test(request)) return;
  const leading = request.match(/^(?:(?:send|post|say|announce)(?: (?:a |this )?message| this)? (?:to|in|into)|tell)\s+([^\s:]+)(?::\s*|\s+)([^]+)$/i);
  if (leading) return { to: leading[1], content: leading[2].trim() };
  const trailing = request.match(/^(?:send|post|say|announce)\s+(.+?)\s+(?:to|in|into)\s+(\S+?)[.!?]*$/i);
  if (trailing) return { to: trailing[2], content: trailing[1].replace(/^["“](.*)["”]$/, "$1") };
  const ping = request
    .replace(/^(?:(?:(?:are you |you['’]re )?(?:ready|there|working|(?:much )?(?:better|smarter))\b(?: now)?(?:,? (?:yes|right))?)\?\s+)?(?:you can |(?:can|could|would) you )(?:please |pls )?/i, "")
    .match(/^(?:ping|mention|notify|tag) me(?: here| (?:over )?(?:in|at|on) (?:the )?([^\s,:.!?]+)(?: channel)?)?(?:,? (?:right|please|pls))?[.!?]*(?::\s*(.+))?$/i);
  if (ping) return { to: ping[1], ping: true, content: ping[2] };
}

function resolve(rooms, name) {
  const id = name.match(/^<#(\d+)>$/)?.[1];
  const label = name.replace(/^#/, "").toLowerCase().replace(/^contributos$/, "contributors");
  const matches = rooms.filter(room => id ? room.id === id : room.name === label);
  if (matches.length === 1) return matches[0];
}

const listed = (guild, ids) => [...ids ?? []].map(id => guild.channels.cache.get(id)).filter(Boolean);

function since(range, time, last) {
  if (!range) return 0;
  const midnight = Math.floor(time / 86_400_000) * 86_400_000;
  if (range === "midnight" || range === "today") return midnight;
  if (range === "yesterday") return midnight - 86_400_000;
  if (range.includes("last")) return last;
  const date = Date.parse(`${range}T00:00:00Z`);
  if (date <= time && new Date(date).toISOString().startsWith(range)) return date;
}

export function channelRequests(scope, run, silence, { github, code, offer, file, request, now = Date.now } = {}) {
  let collecting = false;
  const store = file && gameStore(file);
  const bookmarks = store?.read() ?? {};
  const reviews = new Map();

  async function handle(message, { to, from, content, ping, range, review, preview, details }, target, hush, down) {
    const { guild, channel } = message;
    const kind = preview !== undefined ? "issue" : ping ? "ping" : from ? "feedback" : "message";
    const reply = async (text, action = {}) => {
      if (hush()) return;
      const sent = await message.reply({ ...safe, content: text });
      return { id: sent.id, kind, detail: text, ...action };
    };
    if ((to || ping) && message.author.id !== guild.ownerId) {
      return reply(ping ? "I can only ping the server owner when they ask me to." : permission);
    }
    const owner = message.author.id === guild.ownerId;
    if (!owner && (review || preview !== undefined || range?.includes("last"))) return reply("Only the server owner can review new issue drafts or resume a scan.");
    if (preview !== undefined) {
      const batch = reviews.get(channel.id);
      const item = batch?.drafts[preview - 1];
      const allowed = () => reviews.get(channel.id) === batch && item === batch.drafts[preview - 1] && batch.author === guild.ownerId &&
        now() < batch.until && !hush() && batch.allowed() && !batch.submitting.has(preview);
      if (!offer || !item || !allowed()) return reply("That draft isn't available here. Ask me to triage feedback again.");
      const result = draft(item, `${item.os ?? ""} ${item.version ?? ""}`, details);
      if (!result.report) return reply(`${result} Add the missing details after \`Aris, preview draft ${preview}\`.`);
      const action = { kind, detail: "I showed you a draft. It hasn’t been posted to GitHub." };
      const sent = await offer(message, result.report, {
        action, allowed,
        onSubmit: () => batch.submitting.add(preview),
        onOutcome: ({ rejected }) => {
          batch.submitting.delete(preview);
          // A definite rejection is retryable; an uncertain result must be checked on GitHub first.
          if (!rejected) batch.drafts[preview - 1] = null;
        },
      });
      action.id = sent.id;
      return action;
    }
    if (!target || to && !target.send) return reply(help);
    const elsewhere = target.id !== message.channelId;
    const can = (room, who, right) => !!who && guild.channels.cache.get(room.id)?.permissionsFor(who)?.has([P.ViewChannel, right]);
    const writable = () => !elsewhere || message.author.id === guild.ownerId && can(target, guild.members.me, P.SendMessages);
    const until = silence.until(target.id);
    const stopped = () => hush() || silence.active(target.id) || silence.until(target.id) !== until;
    if (stopped()) return reply(`I’m quiet in that channel until <t:${Math.ceil(until / 1000)}:T>. Ask again then.`, { until, destination: target.name });
    if (!writable()) return reply("I can’t send messages in that channel.");
    const deliver = async data => {
      if (!data || stopped()) return;
      if (!writable() || data.files && !can(target, guild.members.me, P.AttachFiles)) return reply("I can’t send that report here. Check my posting and attachment permissions.");
      const sent = await (elsewhere ? target.send({ ...safe, ...data }) : message.reply({ ...safe, ...data }));
      const detail = `${ping ? "I pinged you" : from ? "I sent the feedback report" : "I posted the message"} ${elsewhere ? `in #${target.name}` : "here"}.`;
      if (!elsewhere) return { id: sent.id, kind, detail, delivered: true };
      const receipt = `${ping ? "Pinged you in" : "Sent to"} <#${target.id}>. [Open message](<${sent.url}>)`;
      return reply(receipt, { delivered: true, detail }).catch(() => ({ kind, detail, delivered: true }));
    };
    if (ping) return deliver({
      content: `<@${guild.ownerId}>${content ? ` ${content}` : ""}`,
      allowedMentions: { ...safe.allowedMentions, users: [guild.ownerId] },
    });
    if (!from) {
      if (!content || /^(?:(?:a |the |this )?message|it|this|that)$/i.test(content)) return reply(help);
      return deliver({ content });
    }
    if (down) return reply("I can’t analyse feedback while my chat service is offline. Nothing was sent.");
    const publicRooms = [...listed(guild, scope.channels), ...listed(guild, scope.forums)].filter(room =>
      !scope.open?.has(room.id) && publicHistory(room, guild.roles.everyone) && memberHistory(room, message));
    const current = /^(?:(?:this|thsi) (?:channel|chat)|here)$/.test(from);
    const broad = /^(?:(?:all )?(?:other |public |server )?channels(?: in (?:this|the) server)?|(?:this |the )?server|everywhere)$/.test(from);
    const sources = current ? [channel] : broad ? publicRooms.filter(room =>
      !from.includes("other") || room.id !== channel.id && room.id !== channel.parentId) : [resolve(publicRooms, from)].filter(Boolean);
    if (!sources.length) return reply(sourceHelp);
    const readable = () => sources.every(room => {
      const live = guild.channels.cache.get(room.id);
      const audience = scope.forums?.has(live?.parentId) ? guild.channels.cache.get(live.parentId) : live;
      return can(room, guild.members.me, P.ReadMessageHistory) && memberHistory(live, message) &&
        (current && !elsewhere && !review || !scope.open?.has(room.id) && publicHistory(audience, guild.roles.everyone));
    });
    if (!readable()) return reply("I can’t share private channel history or read a channel without permission.");
    if (collecting) return reply("I’m already collecting feedback. Please try again when that report is done.");
    const key = `${review ? "triage" : "digest"}:${sources.map(room => room.id).sort().join(",")}`;
    const time = message.createdTimestamp ?? now();
    const start = since(range, time, bookmarks[key]);
    if (start === undefined) return reply("I need a valid start date or an earlier successful scan of the same channels. Try `since yesterday`.");
    collecting = true;
    const type = () => !stopped() && channel.sendTyping().catch(() => {});
    const typing = setInterval(type, 8000).unref();
    try {
      type();
      const cancelled = () => stopped() || !readable();
      if (review) {
        if (!github || !code || !offer) return reply("Issue triage isn’t available right now.");
        const refreshed = await Promise.all([github.refresh(), code.refresh()]).catch(() => null);
        if (!refreshed || !github.current()) return reply("I couldn’t verify current issues and main. No drafts were made.");
      }
      const report = await feedback(run, message, sources, cancelled, { since: start, triage: review, request }).then(result =>
        result && review ? triage(run, result, { github, code }, cancelled) : result && { data: result }).catch(() => null);
      if (stopped()) return reply("Quiet time interrupted the report. I haven’t sent it.");
      if (!readable()) return reply("Channel permissions changed. I haven’t shared the report.");
      if (!report) return reply("I couldn’t finish checking the channel history. Nothing was sent.");
      const result = await deliver(report.data);
      if (result?.delivered) {
        result.checks = ["permitted Discord history"];
        if (review) result.checks.push("the public GitHub issue and PR index", "main");
      }
      if (owner && result?.delivered && !cancelled()) {
        if (review) {
          const batch = { author: message.author.id, drafts: report.drafts, submitting: new Set(), until: now() + 30 * 60_000,
            allowed: () => !cancelled() && writable() };
          reviews.set(target.id, batch);
          setTimeout(() => { if (reviews.get(target.id) === batch) reviews.delete(target.id); }, 30 * 60_000).unref();
        }
        bookmarks[key] = Math.max(time, bookmarks[key] ?? 0);
        try {
          store?.save(bookmarks);
        } catch {
          console.warn("Couldn’t save the feedback scan time.");
        }
      }
      return result;
    } finally {
      clearInterval(typing);
      collecting = false;
    }
  }

  return (message, catchingUp, hush, down = false) => {
    const action = instruction(message);
    if (!action) return;
    const target = action.to ? resolve(listed(message.guild, scope.channels), action.to) : message.channel;
    if (!target && action.content && !action.ping && !/^<?#/.test(action.to)) return;
    if (catchingUp || now() - message.createdTimestamp > 120_000) return Promise.resolve();
    return handle(message, action, target, hush, down).catch(async () => {
      if (hush()) return;
      const detail = "I couldn’t confirm delivery. Check the destination before trying again.";
      const sent = await message.reply({ ...safe, content: detail });
      return { id: sent.id, kind: action.preview !== undefined ? "issue" : action.ping ? "ping" : action.from ? "feedback" : "message", detail };
    });
  };
}
