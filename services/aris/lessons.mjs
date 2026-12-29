import { readFileSync, writeFileSync } from "node:fs";
import { PermissionFlagsBits } from "discord.js";
import { questionIn, suggestionIn } from "./review.mjs";
import { terms, words } from "./words.mjs";

const intro = "Answers staff taught Aris by replying in the log channel. Edit them freely; changes apply to the next message.";
const oneLine = text => text.replace(/\s+/g, " ").trim();

export function lessons(file) {
  // Read each time, so the file can be edited by hand while Aris runs.
  function load() {
    let text = "";
    try {
      text = readFileSync(file, "utf8");
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
    }
    return new Map(text.split(/^## /m).slice(1).map(section => {
      const [question, ...answer] = section.split("\n");
      return [question.trim(), answer.join("\n").trim()];
    }));
  }

  function save(taught) {
    const sections = [...taught].map(([question, answer]) => `## ${question}\n\n${answer}\n`);
    writeFileSync(file, [intro, "", ...sections].join("\n"), { mode: 0o600 });
  }

  function search(query) {
    const wanted = terms(query);
    return [...load()].map(([question, answer]) => {
      const found = words(question);
      return { text: `Q: ${question}\nA: ${answer}`, score: wanted.filter(term => found.has(term)).length };
    }).filter(({ score }) => score > 0).sort((a, b) => b.score - a.score).slice(0, 4).map(({ text }) => text).join("\n");
  }

  // Follows a chain of replies back to the logged question.
  async function logged(message) {
    let current = message;
    for (let i = 0; i < 4 && current?.reference; i++) {
      current = await current.fetchReference().catch(() => null);
      const question = current?.author.id === message.client.user.id && questionIn(current.content);
      if (question) return { question: oneLine(question), suggestion: i === 0 && suggestionIn(current.content) };
    }
    return null;
  }

  async function onReply(message) {
    if (message.author.bot || !message.reference) return;
    const { question, suggestion } = await logged(message) ?? {};
    if (!question) return;
    if (!message.member?.permissions.has(PermissionFlagsBits.ManageGuild)) {
      return message.reply("Only server staff can teach me.");
    }
    const input = oneLine(message.content);
    const answer = /^approve[.!]?$/i.test(input) && suggestion ? suggestion : input;
    const taught = load();
    if (/^(undo|delete|forget)( it| that)?[.!]?$/i.test(answer)) {
      if (!taught.delete(question)) return message.reply("I haven’t been taught an answer to that.");
      save(taught);
      return message.reply("Done, I’ve forgotten that answer.");
    }
    if (!answer.includes(" ") || answer.length > 500) {
      return message.reply("Reply with the full answer in a sentence or two, up to 500 characters.");
    }
    taught.set(question, answer);
    save(taught);
    return message.reply(`Got it. From now on I’ll use: ${answer}\n-# Members can see this answer. Reply **undo** to remove it.`);
  }

  return { search, onReply };
}
