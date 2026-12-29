# Aris

Aris is the Discord Gateway bot for Elaris. In the channels you select, anyone
can ask a browser question, or address Aris by name, mention or reply for help on
any topic. Try “Aris, review PR 918”, “Aris, search the web for Opera Tab Islands”
or “Aris, file a bug”. A bare `Aris` or ping picks up the
member's preceding question. Direct answers can use 1,900 characters.
Unprompted help stays short (350 characters) and out of other people's conversations.

**Aris, what can you do?** describes the current member's tools and permissions.
**Aris, what did you check?** reports sources consulted for the last answer
to that member, including whether a verified live web search ran and the
domains it cited. These questions don't launch another search. Most chat uses
low reasoning effort; history, images and code use medium, and large reviews,
conflicting evidence and explicit double-checks get high effort.

## Connect Discord and Luna

1. Create **Aris** in the [Discord Developer Portal](https://discord.com/developers/applications).
   On **Bot**, enable **Message Content Intent** and generate a bot token.
   Leave **Interactions Endpoint URL** empty so commands arrive over the Gateway.
2. Install it on the Elaris server with `bot` and `applications.commands`.
   Grant **View Channel**, **Send Messages**, **Add Reactions** and **Read Message History** in
   the selected help channels, not Administrator. Members need **Use Application Commands**.
   Under **User Settings → Advanced**, enable Developer Mode to copy server and channel IDs.
3. Install the [Codex CLI](https://developers.openai.com/codex/cli) and sign in with the ChatGPT
   account whose Codex allowance Aris should use. Its login is separate from your own:

   ```sh
   mkdir -p -m 700 ~/.codex-aris
   CODEX_HOME=~/.codex-aris codex login
   ```

   Every member's question draws from that account's limit. OpenAI's terms don't
   normally allow this, so only run it with OpenAI's permission.
4. Set these values in the host's secret manager, or for local testing in
   `services/aris/.env` (ignored by Git, restrict permissions to the owner):

   ```dotenv
   DISCORD_TOKEN=
   DISCORD_GUILD_ID=
   DISCORD_CHANNEL_IDS=
   ```

   Channel IDs are comma-separated. Use dedicated text channels and tell
   members that **even unpinged messages may be sent to OpenAI**. For example:

   > Aris uses OpenAI to answer questions and review recent exchanges. Public
   > research questions may be searched online. Don't share secrets or private
   > data. Use `/issue` to preview a public bug or suggestion.

Aris also reads the public issues and pull requests in `obliqueco/elaris`, without a GitHub token. It
checks for changes every five minutes, and again right before answering a question about GitHub if the last check was over a minute ago. GitHub allows
60 requests an hour, so those extra checks stop when 15 are left. It also fetches `main` and the release tags into refs of its own, under
`refs/aris/`, so it can tell what's fixed but not released. It reads titles, descriptions, dates and labels, not comments. It saves them in
`.github-cache.json`, so a restart only asks for what changed, and it waits when GitHub's hourly limit runs out.

Only listed channels in that server are eligible. DMs, bots, webhooks and
non-image files aren't requests. Up to three PNG, JPEG, WebP or GIF images go to OpenAI with a message Aris
considers answering, or from the message a member pings Aris about. A picture
posted on its own doesn't trigger an answer. An owner-requested public feedback
review can inspect screenshots, including image-only posts (see below).
Aris keeps six exchanges per member **per channel** for an hour after the last answer,
plus the last 60 messages in each text channel for an hour. Direct questions use
the member's own conversation or the answer they replied to. Requests about the room
and unprompted help can use the wider chat (up to 16,000 characters). An image
can follow a reply or a clear reference to it for three minutes, not a different
member's unrelated question. Aris distinguishes earlier images from current
attachments and drops old context on a change of subject or a disputed screenshot.
Aris doesn't log message bodies and uses ephemeral Codex threads.
The provider's own retention policy still applies. Answers come from `guide.md` and the docs of the release
named at the top of it. When a newer stable release comes out, Aris switches to that release's docs and notes by itself, and tells the
review channel that `guide.md` needs updating.

## Files you can edit

Edits to these files apply without a restart:

- `personality.md`: who Aris is and how it talks.
- `rules.md`: a short reminder about using Aris.
- `guide.md`: what it knows about using Elaris.
- `welcome.md`: how it greets new members.
- `answers.md`: answers staff taught it. Git ignores it because it quotes members.
- `memory.md`: what it was asked to remember. Git ignores it because it holds members' notes and Discord IDs.

Members can say "Aris, remember I'm on Linux", "what do you remember about me?" or "forget me". Aris only keeps facts that
help with Elaris, like someone's system or setup, and turns down jokes and made-up rules. It uses a member's notes
only when answering them. Only members with **Manage Server** can save or remove notes for everyone. Notes are sent to OpenAI
with questions. Aris keeps up to 15 per member and 50 for everyone.

## Forums

Set `DISCORD_FORUM_IDS` to a comma-separated list of forum channels, such as bug reports and feature requests. Aris needs
**View Channel**, **Send Messages in Posts** and **Read Message History** there. It answers each new post once: it links a matching
issue, explains the fix, asks for a missing version or OS, or offers to file the issue. After that it only replies to the post's
author when they answer it or ask for help, and to anyone who mentions it. It reads up to 40 messages of a post from Discord each
time, and sends the last 20 to OpenAI. It leaves posts from before it was set up alone until their author writes again.

## Review answers

Set `DISCORD_LOG_CHANNEL_ID` to a separate private channel outside the help and
forum lists where Aris can **View Channel** and **Send Messages**.
Aris posts the question and its answer there when someone reacts 👎 to a reply or tells it an answer
was wrong, and when it can't answer an Elaris question. Everyone in that channel can read quotes from every channel Aris uses.

Members with **Manage Server** can reply to a logged question with the right answer. Aris saves it in `answers.md` and retrieves
matching corrections in every channel. Reply `undo` to remove one, or edit the file.

## Quiet time and learning

Say **Aris shush**, **Elaris shush** or **Aris stop replying**. Aris reacts 🤐 once
and goes silent in that channel for 30 minutes. Mentions, replies, a restart and
reconnecting don't end it. In-flight replies are dropped, and Aris won't answer
missed pings from that period later. Public announcements wait; `/issue` still works
privately. Other channels carry on. The owner or someone with **Manage Server**
can simply say `shush` or `quiet`. For other members, the short command `Aris quiet`
only pauses unsolicited replies until the next direct request or 30 minutes.

During the break Aris refreshes GitHub and the stable release's official docs
(`.release-docs.json`), even if the release hasn't changed. It reviews up to 100
messages (18,000 characters) since the last quiet period here. It picks up to
four relevant reminders from `quiet.mjs` and keeps the latest six per channel.
If a member supplied a concrete correction, Aris checks the cited question,
bot answer and later evidence against the exchange. It sends a proposed answer
to the private review log. Staff can verify it and reply **approve** to that
message, provide their own replacement or ignore it. Only a staff-approved
answer goes into `answers.md` for future questions across the server.

**Aris, what did you learn?** shows the reminders and how often each came up.
**Aris, how many times have you been shushed today?** counts recorded quiet
periods in this channel (UTC), not guesses from recent messages. The ignored
`.quiet.json` stores deadlines, totals, up to two days of start times and
lesson counts by channel, not the transcript or proposed rules. Counts begin
when recording starts. A failed review never cancels quiet time.

## Welcomes and releases

When Discord posts a join message in a listed channel, Aris replies with `welcome.md`, where `{member}` becomes the member's
name. Each person is greeted once, and at most five a minute. `.welcomed.json` keeps their Discord IDs.

Set `DISCORD_RELEASE_CHANNEL_ID` to have Aris post a short summary of each new stable GitHub release there, within about ten
minutes. The first run only records the current release. Until the version at the top of `guide.md` is updated, Aris also answers from the new notes.

## Run

Use Node 24. From the checkout root:

```sh
cd services/aris
npm ci --ignore-scripts
npm test
npm start
```

After a restart or a long disconnect, Aris reads each channel's last 50 messages and answers each member's last ping
or message to it that it missed, up to an hour old.

On macOS, a LaunchAgent can start Aris at login and restart it after a crash. Run `node index.mjs` from this folder with
`KeepAlive` → `SuccessfulExit` set to `false`, and put `node` and `codex` on its `PATH`. If yours is labelled
`com.elaris.aris`, restart it with `launchctl kickstart -k gui/$(id -u)/com.elaris.aris` and stop it with
`launchctl bootout gui/$(id -u)/com.elaris.aris`. Don't also run `npm start`.

Run **one copy** on a machine that stays awake, with outbound HTTPS and WebSocket
access. No public port or Discord webhook is needed.

Aris starts `codex app-server` and gives each ordinary question a new isolated thread with no
tools, files, MCP servers or inherited instructions. It refuses to answer if Codex
doesn't confirm that isolation. Codex 0.179.0 is known to work. Set `ARIS_CODEX_HOME`
to use a different login folder. Most answers time out after 20 seconds; contributor
turns, diffs and history reads allow 90. A timed-out chat turn is retried once.

The ready log follows registration of `/issue`, `/daily`, `/arena` and `/vote` on the server. Test
`How do I import my bookmarks?` without a ping, reply `What about Arc?`,
then mention Aris. Check that other channels stay quiet.

## Context and research

Anyone who addresses Aris in an enabled channel can use these. Aris retrieves
matching guide sections and loads extra material only when relevant:

- Up to 14,000 characters of matching public source from `main`. Aris reads it
  from its own ref, so your branches and files don't change. For release
  questions it uses the versioned docs rather than the development README.
- Up to 300 earlier messages (40,000 characters) from the same text channel on
  request, or up to 1,000 (90,000 characters) for a recap or time range. Times
  are UTC. Named channels must be listed, outside the contributor set and allow
  everyone to view the channel and read its history. The older messages come
  from Discord on demand and aren't saved.
- `AGENTS.md` and `CONTRIBUTING.md`, so its suggestions follow the project's rules.
- The public diffs of pull requests someone asks about: by number, by author ("the PRs from Ash"), their own ("my PRs") or all the open ones.
  That's up to 12 pull requests and 500,000 characters. If it's more, the biggest lose tests and docs first, and Aris is told what it can't see.

On macOS, “Aris search the web for …” starts a live search directly. Luna can
also request one for current external facts. The separate search process gets
only the member's question (and their preceding question for a contextual lookup),
not channel history, private memory, attachments or credentials for Discord.
It must complete a web search and return a source link. Search has a 35-second
timeout and two slots. Both search and image generation use the macOS sandbox
in `hosted.mjs`, not a shell or the ordinary chat thread. They're unavailable
on hosts without that sandbox.

Set `DISCORD_OPEN_CHANNEL_IDS` to private contributor channels also listed in
`DISCORD_CHANNEL_IDS`. They are excluded from named history reads, have no
per-member message or picture cap, and accept general questions without a ping.
Contributors there, and the server owner anywhere, can ask for `Aris usage report`.

## Feedback across channels

Ask in a listed channel or reply to Aris:

- **Aris, give me all feedback from other channels in this server.** Aris replies here, excluding this channel.
- **Aris, give me all feedback from this channel and send it to #contributors.** Aris sends the report there and replies here with a link.
- **Aris, collect feedback from #bug-reports.** This includes active and archived public forum posts.
- **Aris, send a message to #general: The new build is ready.** Aris delivers the text after the colon without notifying mentions.
- **Aris, ping me in #contributors.** Aris mentions the server owner there and replies here with a link. The owner can also say **Aris, ping me here** or add a note after a colon. Only the owner can request a ping, and only their account can be notified.
- **Could you notify me in #contributors, Aris?** Direct requests also understand
  polite phrasing and conversational prefixes like “yes it does @Aris, ping me in #contributors”.
  Quoted instructions and ordinary discussion of Aris aren't commands.

Ask **why?** after a refusal or **did it send?** after a delivery. Aris uses the
result for that member in that channel, including the actual quiet deadline,
without sending again. Issue previews remember confirmation, cancellation,
expiry and the returned GitHub link for follow-ups. These receipts are in memory.

Only the server owner can send anything to another channel. Name one listed
text channel or select it with Discord's `#` picker. Only a new, direct command
can send a message. History, model output, catch-up and requests arriving more
than two minutes late can't trigger a delivery. Quiet time in either channel stops it.

Server-wide reports use the public channels and forums in `DISCORD_CHANNEL_IDS`
and `DISCORD_FORUM_IDS`, not private rooms, contributor chat or staff logs. Channels with role or member
history/view denials are not exported; the requester must also have history access.
A private channel can summarize its own feedback in place, never export it.
Ask for “all channels” instead of “other channels” to include the current public
channel. Aris needs **Read Message History** in each source and **Send Messages**
and **Attach Files** in the destination.

The owner's request scans the available text history up to the command.
Other members can request a summary here using the latest 1,000 messages per
channel or forum post. Aris skips bots and webhooks, strips mentions, replaces
author IDs with temporary numbers and processes the text in batches without
saving transcripts. Reports link back to the supporting messages. If the
results won't fit in one Discord message, Aris attaches `feedback.md` with
the full list. One report runs at a time.

### Review new issues

The server owner can ask:

- **Aris, check all feedback since yesterday, skip anything already filed or fixed, and show me the new issue drafts.**
- **Aris, triage feedback from #general since last time and send it to #contributors.**
- **Aris, preview draft 1** in the report's destination. Supply missing fields
  like **Aris, preview draft 1 on Linux 0.4.0**. Check the exact public text and
  click **Post publicly** on that draft. No bulk or automatic publishing.

Triage defaults to the enabled public channels and forums. Private history
can't be used, even in place. It compares grouped reports to matching issues,
open and merged PRs, and changes on `main`. These are suggested matches, not
a guarantee against duplicates. It reads up to 12 relevant public images per
scan, at most three per batch, using Discord's image proxy. The report shows
how many were read. The review links to the source messages, but those links,
names and images aren't fields in the GitHub submission. Each preview uses
one report's OS and build, not a mix of different people's setups.

Both summaries and triage accept **since today**, **since yesterday**,
**since YYYY-MM-DD** (midnight UTC) and, for the owner, **since last time**.
The last option starts at the previous successful delivery for the same type
of scan and source channels. `.feedback.json` stores only scan times keyed by
type and channel IDs. Drafts are kept in memory in the destination for 30
minutes or until the next review there. Permissions are checked again before
publishing. If the GitHub comparison fails, the scan doesn't advance.

## Pictures

In any listed channel, but not in forum posts, people can ask Aris to make a picture, or to change one that's attached or replied to. Each takes about
half a minute, and Aris makes two at a time at most. Everyone gets two an hour, except in contributor channels, which have no cap.
Pictures stop once either account limit is 80% used.

Codex can only offer its picture tool with isolation off, so `hosted.mjs` starts a separate Codex for each picture with its other tools switched
off, inside a macOS sandbox. It can't run commands, read your files or change Aris's Codex settings. It can only use Aris's sign-in and an empty
folder that's deleted afterwards. This needs macOS; on Linux, Aris says it can't make pictures.

## When Codex stops working

If Aris loses its ChatGPT sign-in, uses up its Codex limit or fails three chat
turns in a row, it mentions the server owner in the review channel, at most
once an hour. In each channel, one member an hour hears that chat is down.
Quiet time, owner pings and literal posts, receipts, `/issue` and complete
multiline report previews still work. Feedback analysis needs the model.
Aris checks every two minutes without using the limit, picks up a new sign-in
by itself, and then answers what it missed in the last hour. Usage probes
time out after 12 seconds. Failed probes clear stale usage and pause drawing,
not working chat. Three misses rotate the connection without cutting off active replies.

## Limits

`limits.mjs` caps what Aris sends to Luna. The caps are in memory, so a restart resets them.

| | Per member | Whole server |
| --- | --- | --- |
| Direct requests, follow-ups and forum help | 15 a minute | 60 a minute |
| Unsolicited checks | 3 a minute, 15 an hour | 8 a minute, 60 an hour, 400 a day |
| Pictures | 2 an hour | 2 at a time |

Unsolicited checks don't consume the direct-request budget. A conversation
doesn't have an hourly small-talk cap. The server owner and contributor channels
are exempt from the message caps. All requests still share the account's quota.

Unpinged messages are only sent if they look like they're about Elaris or come within five minutes of Aris answering that
member. In contributor channels, any question or mention
of a pull request is sent too.

Aris is told who the member was last talking with. If someone else has spoken since Aris answered them, or they've just replied to or
pinged another person, it stays out unless the message is clearly for it. In public channels it still helps someone new with a question.
Unprompted replies pause for 15 minutes when the Codex allowance runs out.

## Elaris Daily

Run `/daily` in any listed channel to post a public game card. **Play** starts your timer and opens three
private clues. Pick a feature and optionally type its default macOS or Linux
shortcut (for example `⌘⇧T` or `Ctrl+Shift+T`). Closing and reopening the form
keeps the original timer. You get one submission per UTC day across all channels.

A correct guess earns 100 points, plus 60 minus one per full second (minimum
zero speed points), plus 25 for the correct shortcut. The public card shows
today’s top ten solvers by points, then time, without revealing the answer. Use
**Refresh scores** to include results from other cards.
Everyone gets the same puzzle. A new one starts at midnight UTC.

To post a **Play** invitation automatically, set `DISCORD_DAILY_CHANNEL_ID` to
one of `DISCORD_CHANNEL_IDS`. Otherwise the game runs only on demand. Aris
checks on startup and every minute. Keep `.daily.json` writable and persistent:
it holds the puzzle rotation, posting status and the current round’s Discord
user IDs, times and scores. Aris never stores shortcut text or sends guesses to Luna.

## Feature Arena

`/arena` opens a public match. Pick either feature to bet 10 play points before
the 60-second countdown ends. One bet per member. The card updates hit by hit:
each hit is a coin flip and the first to two wins. The champion defends its title
next time. There’s one match per server, with five minutes between the close of
betting and the next challenge.

Players start with 100 points. A win pays 20 including the stake. At zero the
next stake is free. Points have no cash value and are separate from quiz scores.
**My stats** is private. Keep `.arena.json` writable across restarts for the
current match, Discord IDs, bets, balances and win/loss records.

### Local voice notes

To give Aris a voice, grant **Send Voice Messages** in the game channels and
run this once as the account running the bot, from `services/aris`. Install
[uv](https://docs.astral.sh/uv/) and FFmpeg with `libopus` first. Review the
[NeuTTS Mini 1 licence and access terms](https://huggingface.co/neuphonic/neutts-mini-1)
and obtain access using the same Hugging Face account you sign in with below.

```sh
uv venv --python 3.12 ~/.local/share/aris/neutts
uv pip install --python ~/.local/share/aris/neutts/bin/python neutts==2.0.1
~/.local/share/aris/neutts/bin/hf auth login
~/.local/share/aris/neutts/bin/python voice.py
```

Setup downloads the NeuTTS Mini 1 CPU weights and renders ten scripted victory
lines locally with the built-in Amelia voice. It also downloads the 107 MB dictionary the two Japanese voices need. Only the winning clip goes
to Discord, as a separate voice note after the public result. Re-run `voice.py`
after editing the lines. Remove `~/.local/share/aris/neutts-mini-1/arena-voice.json` to
disable victory clips. Audio failures don’t affect payouts or replay a match.

Restart Aris after setup. Try “Aris, send a voice note explaining Peek”.
Aris has NeuTTS's 22 built-in voices: two English ones, and others for German, Spanish, French, Italian, Portuguese, Japanese, Korean and Chinese that
can also speak English with an accent. It picks one itself, keeps it for that channel until someone wants another, and lists them if asked. Try “say hi as
Oscar” or “say it in a German accent”. The list is in `voice.mjs`. People can ask Aris to remember the one they like.

When addressed directly, Aris can also choose a spoken reply for a joke or
celebration, at most once per channel every 30 minutes. “Text only” skips
audio. Voice replies have no duplicate text. If generation or delivery fails,
Aris sends the text instead. Only the answer is synthesized locally, without
an audio API or saved chat recordings. Missed messages are text only. The bot
needs `ffmpeg` on its PATH or in `/opt/homebrew/bin`. Chat synthesis uses the
local model files with telemetry off and does not require a Hugging Face login
at runtime. Move `~/.local/share/aris/neutts` aside and restart to disable chat speech.

## Feature Vote

`/vote` posts a public ballot with links to feature requests. Pick one from the
menu to vote or switch, or **Withdraw vote**. Totals are shared across the
server; **Refresh totals** updates older cards. Only the voter sees their
confirmation. `.vote.json` maps each voter’s Discord ID to one issue number.
Edit the shortlist in `vote.mjs`; the GitHub cache hides closed requests and
their votes. Voting doesn't change GitHub or commit the project to a release.

## Public issues

Ask Aris in chat to file a bug or suggestion, or use `/issue`. Suggestions need
only the idea. For example, “Aris, draft the feature request Sam proposed above”
can use up to 30 preceding messages in the same channel if you can read its history.
For bugs, include the OS and version. `v0.5.0 dev`, `v0.5.0 (dev)` and `0.5.0-dev` all work.
For an immediate preview, put the request, build details and description on separate lines:

```text
Aris file a bug
macOS v0.5.0 dev
Scrolling stutters on a 120 Hz display.
```

For bugs Luna uses the reporting member's own setup. The draft is visible
in the channel, and only that member can post it.

`/issue` takes a kind, title and description, plus Elaris version and OS for bugs. Only the
requester sees the preview. Try **Cancel** to test without posting. **Post publicly**
within two minutes sends only those fields and consent to the
[feedback Worker](../feedback/README.md). The Worker uses the existing
`elaris-feedback` GitHub App. Aris needs no GitHub token or private key.
Names, attachments and other chat are not added. Luna cannot publish anything itself.
Report [security problems privately](https://github.com/obliqueco/elaris/security/advisories/new).

Aris saves the issue number and the member's Discord ID in `.reports.json`. Ask
**Aris, what happened to my issue?** in the same channel for the last report
still being tracked, or **Aris, has #123 shipped?** for a public status check.
Private `/issue` watches are never looked up by member in chat.

Aris checks every five minutes. It reports closure separately from release.
It looks for a closing commit on `main` or a linked merged PR and checks which
published stable tags contain the change. A later date alone isn't proof. If
it can't establish the link, it doesn't announce a release. Notifications go
to the original channel or a DM for `/issue`. After a verified release or a
closure as duplicate or not planned, Aris drops the watch.

Aris blocks repeat submissions of the same report by the same member for ten minutes.
Different reports, including another OS, can go through immediately. The Worker also
limits the host IP to eight per UTC hour and shares 60 per UTC day with
other clients. If confirmation fails, check GitHub before trying again.
