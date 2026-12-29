import {
  ActionRowBuilder, ButtonBuilder, ButtonStyle, MessageFlags, SlashCommandBuilder,
} from "discord.js";
import { validate } from "../feedback/worker.mjs";
import { issueContent } from "../feedback/github.mjs";
import { release } from "./draft.mjs";
import { place } from "./forum.mjs";

const endpoint = "https://elaris-feedback.theoslater1.workers.dev/v1/report";
const security = "https://github.com/obliqueco/elaris/security/advisories/new";

export const command = new SlashCommandBuilder()
  .setName("issue")
  .setDescription("Preview a public Elaris issue privately. Not for security reports.")
  .addStringOption(o => o.setName("kind").setDescription("Type of feedback").setRequired(true)
    .addChoices({ name: "Bug", value: "bug" }, { name: "Suggestion", value: "suggestion" }))
  .addStringOption(o => o.setName("title").setDescription("Short summary").setRequired(true).setMaxLength(100))
  .addStringOption(o => o.setName("description").setDescription("Steps, expected result and actual result, or your suggestion. No private data.")
    .setRequired(true).setMinLength(10).setMaxLength(500))
  .addStringOption(o => o.setName("version").setDescription("Bugs only: Elaris version from Settings → About, e.g. 0.4.0 or v0.5.0 (dev)")
    .setMaxLength(48))
  .addStringOption(o => o.setName("os").setDescription("Bugs only: operating system")
    .addChoices({ name: "macOS", value: "macos" }, { name: "Linux", value: "linux" }));

async function publish(report, request) {
  try {
    const response = await request(endpoint, {
      method: "POST",
      redirect: "error",
      headers: { "Content-Type": "application/json" },
      signal: AbortSignal.timeout(20000),
      body: JSON.stringify({ ...report, public: true }),
    });
    if (response.status === 429) return { content: "The feedback limit was reached. Try again later.", rejected: true };
    if (response.status === 201) {
      const { url } = await response.json();
      if (/^https:\/\/github\.com\/obliqueco\/elaris\/issues\/[1-9]\d*$/.test(url)) return { content: `Filed: <${url}>`, number: Number(url.split("/").at(-1)) };
    }
  } catch {
    console.warn("Feedback request failed.");
  }
  return { content: "I couldn’t confirm submission. Check <https://github.com/obliqueco/elaris/issues> before retrying." };
}

export function issues(scope, request = fetch, onFiled = () => {}) {
  const submitted = new Set();
  const key = (user, report) => JSON.stringify([user, report.kind, report.os, report.version, report.description.toLowerCase().replace(/\s+/g, " ")]);
  const limited = "Please wait 10 minutes before posting the same report again.";

  function preview(report, where) {
    const { title, body } = issueContent(report);
    const text = `${title}\n\n${body}`.replaceAll("`", "`\u200b");
    if (text.length > 1700) return null;
    return {
      content: `Post this publicly to **obliqueco/elaris**? Remove private data. [Report security issues privately](${security}). ` +
        `I’ll tell you ${where} when it’s fixed.\n` +
        `\`\`\`\n${text}\n\`\`\``,
      components: [new ActionRowBuilder().addComponents(
        new ButtonBuilder().setCustomId("publish").setLabel("Post publicly").setStyle(ButtonStyle.Danger),
        new ButtonBuilder().setCustomId("cancel").setLabel("Cancel").setStyle(ButtonStyle.Secondary),
      )],
    };
  }

  async function confirm(prompt, user, report, edit, channel, minutes = 2, { action, allowed = () => true, onSubmit, onOutcome } = {}) {
    const finish = (content, update = edit) => {
      if (action) action.detail = content;
      return update({ content, components: [] });
    };
    const click = await prompt.awaitMessageComponent({
      filter: button => button.user.id === user,
      time: minutes * 60000,
    }).catch(() => null);
    if (!click) return finish("Preview expired. Nothing posted.");
    const update = data => click.update(data);
    if (click.customId !== "publish") return finish("Cancelled. Nothing posted.", update);
    if (!allowed()) return finish("This preview is no longer available. Nothing posted.", update);
    const id = key(user, report);
    if (submitted.has(id)) return finish(limited, update);
    submitted.add(id);
    try {
      await click.update({ content: "Posting to GitHub…", components: [] });
      if (!allowed()) {
        submitted.delete(id);
        return finish("This preview is no longer available. Nothing posted.");
      }
      onSubmit?.();
    } catch (error) {
      submitted.delete(id);
      throw error;
    }
    if (action) action.detail = "I’m waiting for GitHub to confirm the submission.";
    const result = await publish(report, request);
    if (result.rejected) submitted.delete(id);
    else setTimeout(() => submitted.delete(id), 600000).unref();
    // The receipt is authoritative even if the local tracking file cannot be saved.
    if (action) action.detail = result.content;
    onOutcome?.(result);
    if (result.number) {
      try {
        onFiled({ number: result.number, user, channel });
      } catch {
        console.warn("Could not save issue tracking.");
      }
    }
    await finish(result.content);
  }

  const onCommand = async interaction => {
    if (!interaction.isChatInputCommand() || interaction.commandName !== command.name ||
        interaction.guildId !== scope.guildId) return;
    const tell = content => interaction.reply({ content, flags: MessageFlags.Ephemeral });
    if (!place(scope, interaction)) return tell("Use /issue in an Aris help channel.");
    const user = interaction.user.id;
    const { kind, title, description, os, version } = Object.fromEntries(command.options.map(({ name, required }) =>
      [name, interaction.options.getString(name, required)]));
    const setup = kind === "bug" ? { os, version: release(version?.trim() ?? "") } : {};
    const report = validate({ kind, title, description, ...setup, public: true });
    if (!report) return tell(kind === "bug" ? "Bugs need your OS and exact Elaris version (e.g. 0.1.0-beta.1). Check the title and description too." :
      "Check your title and description (at least 10 characters).");
    if (submitted.has(key(user, report))) return tell(limited);
    const draft = preview(report, "in a DM");
    if (!draft) return tell("Too many lines to preview. Please shorten the description.");
    const shown = await interaction.reply({
      ...draft,
      flags: MessageFlags.Ephemeral | MessageFlags.SuppressEmbeds,
      withResponse: true,
    });
    await confirm(shown.resource.message, user, report, data => interaction.editReply(data));
  };

  onCommand.offer = async (message, report, options = {}) => {
    const user = message.author.id;
    const unavailable = text => {
      if (options.action) options.action.detail = text;
      return message.reply(text);
    };
    if (submitted.has(key(user, report))) return unavailable(limited);
    const draft = preview(report, "here");
    if (!draft) return unavailable("That’s too long to preview. Please give me a shorter description.");
    const sent = await message.reply({ ...draft, flags: MessageFlags.SuppressEmbeds });
    // People come back to forum posts hours later, so those drafts stay open for a day.
    const minutes = place(scope, message) === "forum" ? 24 * 60 : 2;
    confirm(sent, user, report, data => sent.edit(data), message.channelId, minutes, options).catch(() => console.warn("Issue confirmation failed."));
    return sent;
  };
  return onCommand;
}
