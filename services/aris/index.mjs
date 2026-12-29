import { readFileSync, writeFileSync } from "node:fs";
import { Client, Events, GatewayIntentBits, MessageFlags, Options, Partials } from "discord.js";
import { arena, arenaCommand } from "./arena.mjs";
import { channelRequests } from "./channels.mjs";
import { chat, link } from "./chat.mjs";
import { codex, usageText } from "./codex.mjs";
import { daily, dailyCommand } from "./daily.mjs";
import { drawing } from "./draw.mjs";
import { missedPosts } from "./forum.mjs";
import { docs } from "./docs.mjs";
import { health } from "./health.mjs";
import { command, issues } from "./issues.mjs";
import { lessons } from "./lessons.mjs";
import { luna } from "./luna.mjs";
import { memory } from "./memory.mjs";
import { pulls } from "./pulls.mjs";
import { quietMode } from "./quiet.mjs";
import { releases } from "./releases.mjs";
import { issueEvidence, reports } from "./reports.mjs";
import { review } from "./review.mjs";
import { source } from "./source.mjs";
import { tracker } from "./tracker.mjs";
import { vote, voteCommand } from "./vote.mjs";
import { webSearch } from "./web.mjs";
import { welcome } from "./welcome.mjs";

try {
  process.loadEnvFile(new URL(".env", import.meta.url));
} catch {}

function required(name) {
  const value = process.env[name]?.trim();
  if (!value) throw new Error(`Missing ${name}`);
  return value;
}

const guildId = required("DISCORD_GUILD_ID");
const channels = new Set(required("DISCORD_CHANNEL_IDS").split(",").map(id => id.trim()));
const dailyChannel = process.env.DISCORD_DAILY_CHANNEL_ID?.trim();
if (dailyChannel && !channels.has(dailyChannel)) {
  throw new Error("DISCORD_DAILY_CHANNEL_ID must be one of DISCORD_CHANNEL_IDS.");
}
const logChannel = process.env.DISCORD_LOG_CHANNEL_ID?.trim();
const releaseChannel = process.env.DISCORD_RELEASE_CHANNEL_ID?.trim();
const open = new Set((process.env.DISCORD_OPEN_CHANNEL_IDS ?? "").split(",").map(id => id.trim()).filter(Boolean));
if (![...open].every(id => channels.has(id))) throw new Error("DISCORD_OPEN_CHANNEL_IDS must be among DISCORD_CHANNEL_IDS.");
const forums = new Set((process.env.DISCORD_FORUM_IDS ?? "").split(",").map(id => id.trim()).filter(Boolean));
if (![guildId, ...channels, ...forums, ...[logChannel, releaseChannel].filter(Boolean)].every(id => /^\d{17,20}$/.test(id))) {
  throw new Error("Set a Discord server ID and comma-separated channel IDs.");
}
const token = required("DISCORD_TOKEN");
const run = codex();
if (logChannel && (channels.has(logChannel) || forums.has(logChannel))) throw new Error("Keep the private review log outside the help channels.");
const scope = { guildId, channels, forums, open, community: channels.difference(open) };
const tellStaff = async (content, ping) => {
  if (!logChannel) return;
  const channel = await client.channels.fetch(logChannel);
  const { ownerId } = channel.guild;
  await channel.send(ping ? { content: `<@${ownerId}> ${content}`, allowedMentions: { users: [ownerId] } } : { content });
};
const status = health((content, ping) => {
  tellStaff(content, ping).catch(error => console.warn(`Couldn't tell staff about Codex. ${error.message}`));
});
let used;
let windows = [];
async function checkUsage() {
  if (status.down()) run.restart();
  try {
    windows = await run.usage();
    used = Math.max(0, ...windows.map(({ usedPercent }) => usedPercent));
  } catch (error) {
    console.warn(`Couldn't check the Codex limit. ${error.message}`);
    windows = [];
    used = undefined;
    if (status.unchecked()) run.restart();
    return;
  }
  const since = status.checked(used);
  if (since && client.isReady()) await catchUp(since);
}
const game = daily(scope, `${import.meta.dirname}/.daily.json`);
const github = tracker(fetch, new URL(".github-cache.json", import.meta.url));
const pages = docs(fetch, `${import.meta.dirname}/.release-docs.json`);
const code = source();
const evidence = issueEvidence(github, code);
const silence = quietMode({
  file: `${import.meta.dirname}/.quiet.json`, run,
  propose: logChannel ? (...args) => answers.correction(...args) : undefined,
  refresh: async () => {
    await Promise.allSettled([github.refresh(), code.refresh(), github.releases()]);
    await pages.update(github.latest()?.name ?? pages.version(), { force: true });
  },
});
const onVote = vote(scope, `${import.meta.dirname}/.vote.json`, github);
const client = new Client({
  intents: [GatewayIntentBits.Guilds, GatewayIntentBits.GuildMessages, GatewayIntentBits.GuildMessageReactions,
    GatewayIntentBits.MessageContent],
  partials: [Partials.Message, Partials.Reaction, Partials.User],
  allowedMentions: { parse: [], repliedUser: false },
  makeCache: Options.cacheWithLimits({ ...Options.DefaultMakeCacheSettings, MessageManager: 0 }),
});

const filed = reports(github, async ({ user, channel }, text) => {
  const target = channel ? await client.channels.fetch(channel) : await client.users.fetch(user);
  if (channel && silence.active(channel)) return false;
  await target.send({
    content: channel ? `<@${user}> ${link(text)}` : link(text),
    allowedMentions: { users: [user] }, flags: MessageFlags.SuppressEmbeds,
  });
}, new URL(".reports.json", import.meta.url), evidence.proof);
const news = releases(github, run, async data => {
  const channel = await client.channels.fetch(releaseChannel);
  if (silence.active(releaseChannel)) return false;
  return channel.send(data);
}, `${import.meta.dirname}/.release.json`, tellStaff);
const taught = lessons(new URL("answers.md", import.meta.url));
const sync = async () => {
  code.update().catch(error => console.warn(`Couldn't update the source. ${error.message}`));
  try {
    await github.sync();
    await github.releases();
    await pages.update(github.latest()?.name).catch(error => console.warn(`Couldn't get the new release's docs. ${error.message}`));
    if (!client.isReady()) return;
    if (releaseChannel && !silence.active(releaseChannel)) await news.check();
    await filed.check();
  } catch (error) {
    console.warn(`GitHub sync failed. ${error.message}`);
  }
};
setInterval(sync, 5 * 60_000).unref();
const battles = arena({ ...scope, silence }, `${import.meta.dirname}/.arena.json`, async (channel, message, data) => {
  const target = await client.guilds.cache.get(guildId).channels.fetch(channel);
  return target.messages.edit(message, data);
});
const answers = review(scope, async data => {
  if (logChannel) await (await client.channels.fetch(logChannel)).send(data);
});
const onCommand = issues(scope, fetch, filed.add);
const onMessage = chat(scope, luna(run, github.search, { web: webSearch(), taught: taught.search, latest: github.latest, pages, code: code.search, project: code.project, diffs: pulls(github),
  refresh: () => Promise.all([github.refresh(), code.refresh()]), commits: code.commits, evidence: evidence.forQuery }), onCommand.offer, Date.now, {
  ...answers, usage: () => used, account: () => usageText(windows), draw: drawing(), health: status, greet: welcome(`${import.meta.dirname}/.welcomed.json`),
  issueStatus: (message, text) => evidence.lookup(message, text, filed.latest),
  notes: memory(new URL("memory.md", import.meta.url)), silence,
  route: channelRequests(scope, run, silence, { github, code, offer: onCommand.offer, file: `${import.meta.dirname}/.feedback.json` }),
});

client.on(Events.Error, () => console.error("Discord connection error."));
client.once(Events.ClientReady, async ready => {
  try {
    const guild = ready.guilds.cache.get(guildId);
    if (!guild) throw new Error();
    for (const entry of [command, dailyCommand, arenaCommand, voteCommand]) await guild.commands.create(entry);
    setInterval(() => {
      if (client.isReady()) battles.tick().catch(() => console.warn("Arena update failed."));
    }, 2000).unref();
    if (dailyChannel) {
      const post = () => !silence.active(dailyChannel) && game.announce(data => guild.channels.cache.get(dailyChannel).send(data))
        .catch(() => console.warn("Couldn’t post the daily game. Check the channel and permissions."));
      post();
      setInterval(post, 60_000).unref();
    }
    console.log("Aris is ready.");
    sync();
  } catch {
    console.error("Check the server ID, bot invitation and application command permissions.");
    await client.destroy();
    process.exitCode = 1;
  }
});
const onlineFile = new URL(".online", import.meta.url);
let online = Date.now();
try {
  online = Number(readFileSync(onlineFile, "utf8")) || online;
} catch {}
let caughtUp = false;
function markOnline() {
  online = Date.now();
  writeFileSync(onlineFile, String(online));
}
setInterval(() => {
  // A long gap means the computer slept, so keep the old time until Aris has caught up.
  if (caughtUp && client.isReady() && Date.now() - online < 60_000) markOnline();
}, 10_000).unref();
client.on(Events.ShardResume, () => { if (caughtUp) markOnline(); });
async function catchUp(since) {
  const guild = client.guilds.cache.get(guildId);
  for (const id of channels) {
    try {
      const messages = await (await client.channels.fetch(id)).messages.fetch({ limit: 50 });
      const people = new Set(messages.filter(message => !message.author.bot).map(message => message.author.id));
      await Promise.all([...people].map(person => guild.members.fetch(person).catch(() => null)));
      await onMessage.catchUp(messages.values(), since);
    } catch (error) {
      console.warn(`Couldn't catch up on a channel. ${error.message}`);
    }
  }
  if (forums.size) {
    try {
      const { threads } = await guild.channels.fetchActiveThreads();
      for (const message of await missedPosts([...threads.filter(thread => forums.has(thread.parentId)).values()], since)) {
        await onMessage(message, true);
      }
    } catch (error) {
      console.warn(`Couldn't catch up on the forums. ${error.message}`);
    }
  }
}
// Fires on startup and whenever Discord starts a new session, such as after the computer slept.
client.on(Events.ShardReady, async () => {
  await catchUp(online);
  caughtUp = true;
  markOnline();
});
client.on(Events.MessageCreate, message => {
  const handle = message.channelId === logChannel ? taught.onReply : onMessage;
  handle(message).catch(() => console.warn("Discord reply failed."));
});
client.on(Events.MessageReactionAdd, (reaction, user) => {
  answers.onReaction(reaction, user).catch(error => console.warn(`Couldn't log a reaction. ${error.message}`));
});
client.on(Events.InteractionCreate, interaction => {
  if (interaction.isChatInputCommand() && interaction.commandName !== command.name && silence.active(interaction.channelId)) {
    const until = Math.ceil(silence.until(interaction.channelId) / 1000);
    interaction.reply({ content: `I’m quiet here until <t:${until}:t>.`, flags: MessageFlags.Ephemeral }).catch(() => {});
    return;
  }
  for (const handle of [onCommand, game.interact, battles.interact, onVote]) {
    handle(interaction).catch(() => console.warn("Discord interaction failed."));
  }
});
for (const signal of ["SIGTERM", "SIGINT"]) {
  process.once(signal, () => {
    run.stop();
    client.destroy();
  });
}
checkUsage();
setInterval(checkUsage, 2 * 60_000).unref();
try {
  await client.login(token);
} catch {
  console.error("Discord login failed. Check the bot token and Message Content Intent.");
  await client.destroy();
  process.exitCode = 1;
}
