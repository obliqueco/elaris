import { MessageFlags } from "discord.js";
import { place } from "./forum.mjs";

const missing = "(The question was deleted or had no text.)";
const quote = text => text.slice(0, 550).toWellFormed().replace(/^/gm, "> ");

const asked = "**They’d asked**";
const said = "**Aris said**";
const proposal = "**👎 Quiet review**";
const proposed = "**Suggested answer (unverified)**";

export function suggestionIn(content) {
  if (!content.startsWith(`${proposal} in <#`)) return;
  return content.split(`\n${proposed}\n`)[1]?.match(/^> (.+)\n-# Reply /)?.[1];
}

// Reads the question back out of a logged post, or what Aris said if the question is gone.
export function questionIn(content) {
  if (!/^\*\*(👎|❓)/u.test(content)) return null;
  const quoteAfter = text => text?.match(/^(?:> .*(?:\n|$))+/m)?.[0].replace(/^> /gm, "").trim();
  const question = quoteAfter(content.includes(asked) ? content.split(asked)[1] : content.split(said)[0]);
  if (question && question !== missing) return question;
  const answer = quoteAfter(content.split(said)[1]);
  return answer ? `Aris said: ${answer}` : null;
}

// Posts answers that need work to a private channel, so the guide can be improved.
export function review(scope, post) {
  const seen = new Set();

  async function send(heading, message, question, answer, complaint) {
    const lines = [`**${heading}** in <#${message.channelId}> · [Open](<${message.url}>) · Reply to teach me the right answer`];
    if (complaint) lines.push(quote(complaint), asked);
    lines.push(quote(question));
    if (answer) lines.push(said, quote(answer));
    await post({ content: lines.join("\n"), flags: MessageFlags.SuppressEmbeds, allowedMentions: { parse: [] } });
  }

  async function questionFor(answer) {
    const question = answer.reference ? await answer.fetchReference().catch(() => null) : null;
    return question?.content || missing;
  }

  async function correction(message, question, answer, evidence, replacement) {
    const clean = text => text.replace(/<[@#][!&]?\d+>|https?:\/\/\S+|\S*@\S+|[\w-]{36,}|\b\d{15,}\b/gi, "[redacted]")
      .replace(/[*`>]/g, "").replace(/\s+/g, " ").trim().slice(0, 350).toWellFormed();
    const lines = [
      `${proposal} in <#${message.channelId}> · [Open](<${message.url}>)`,
      asked, quote(clean(question)), said, quote(clean(answer)), "**Member correction**", quote(clean(evidence)),
      proposed, quote(clean(replacement)),
      "-# Reply **approve** only after verifying the question and answer are safe to share server-wide, or reply with a replacement.",
    ];
    await post({ content: lines.join("\n"), flags: MessageFlags.SuppressEmbeds, allowedMentions: { parse: [] } });
  }

  async function onReaction(reaction, user) {
    const { message } = reaction;
    if (!reaction.emoji.name?.startsWith("👎") || user.bot || !place(scope, message) || seen.has(message.id)) return;
    seen.add(message.id);
    const answer = await message.fetch();
    if (answer.author.id !== answer.client.user.id || !answer.content) return;
    await send("👎 Bad answer", answer, await questionFor(answer), answer.content);
  }

  // Someone told Aris in chat that an answer was wrong. The answer's ID is missing if Aris can't tell which one.
  async function bad(message, id) {
    const found = id ? await message.channel.messages.fetch(id).catch(() => null) : null;
    const answer = found?.author.id === message.client.user.id ? found : null;
    await send("👎 Told it was wrong", message, answer ? await questionFor(answer) : missing, answer?.content, message.content);
  }

  const unsure = (message, question, answer) => send("❓ Couldn’t answer", message, question, answer);
  return { onReaction, unsure, bad, correction };
}
