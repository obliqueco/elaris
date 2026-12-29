import { PermissionFlagsBits as P } from "discord.js";
import { pictures } from "./images.mjs";

const historyRights = [P.ViewChannel, P.ReadMessageHistory];

// The role called @everyone is not the whole audience: member and role overwrites can
// still deny access. Do not export history from such a channel into another room.
export function publicHistory(channel, everyone) {
  return !!everyone && !!channel?.permissionsFor?.(everyone)?.has(historyRights) &&
    ![...(channel.permissionOverwrites?.cache?.values() ?? [])].some(({ deny }) => deny.any(historyRights));
}

export function memberHistory(channel, message) {
  return !!channel && (message.author.id === message.guild?.ownerId ||
    !!channel.permissionsFor?.(message.member ?? message.author.id)?.has(historyRights));
}

const time = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit", timeZone: "UTC" }).format;

export async function* messagePages(channel, before, most = Infinity) {
  for (let read = 0; read < most;) {
    const limit = Math.min(most - read, 100);
    const page = [...(await channel.messages.fetch({ limit, before, cache: false })).values()].sort((a, b) => b.createdTimestamp - a.createdTimestamp);
    if (!page.length) break;
    if (page.at(-1).id === before) throw new Error("Discord history did not advance");
    yield page;
    if (page.length < limit) break;
    read += page.length;
    before = page.at(-1).id;
  }
}

// Reads back through a channel, newest messages first, until it has enough of them. Returns them oldest first.
export async function readBack(channel, nameOf, { before, after, most = 300, room = 40_000, bot, rows } = {}) {
  const lines = [];
  let left = room;
  for await (const page of messagePages(channel, before, most)) {
    for (const message of page) {
      if (message.createdTimestamp < after) return lines.reverse().join("\n");
      if (message.webhookId || message.author.bot && message.author.id !== bot) continue;
      const replied = message.mentions?.repliedUser;
      const text = (message.cleanContent ?? message.content).replace(/\s+/g, " ").trim().slice(0, 1000);
      const line = `[${time(message.createdTimestamp)}] ${nameOf(message)}${replied ? ` → ${nameOf({ author: replied })}` : ""}: ${text}${pictures(message).length ? " [picture]" : ""}`;
      left -= line.length;
      if (left < 0) return lines.reverse().join("\n");
      if (text || pictures(message).length) {
        lines.push(line);
        rows?.unshift({ author: message.author.id, to: replied?.id, text });
      }
    }
  }
  return lines.reverse().join("\n");
}
