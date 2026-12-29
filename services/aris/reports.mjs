import { readFileSync, writeFileSync } from "node:fs";

function included(releases, proof) {
  return releases.findLast(release => !release.prerelease && proof?.tags.includes(release.name));
}

// Current status must not be answered from an old submission receipt.
export function currentIssueQuestion(question) {
  const text = question.replace(/^(?:hey )?aris\b[\s,:!]*/i, "").replace(/[?!. ]+$/, "");
  return /^(?:what (?:happened to|about|is the status of)|where is) (?:my|that|the) (?:github )?(?:issue|report|bug)(?: yet)?$/i.test(text);
}

export function issueEvidence(github, source) {
  const proof = number => source.proof(github.get(number), github.closing(number));

  async function status(number) {
    const item = github.get(number);
    if (!item) return `I don’t have number ${number} in my GitHub data. I can’t verify its status.`;
    const state = item.pull_request?.merged_at ? "merged" : item.state_reason === "not_planned" ? "closed as not planned" :
      item.state_reason === "duplicate" ? "closed as a duplicate" : item.state;
    const heading = `#${number} is ${state}${github.current() ? "" : " in my last GitHub snapshot, which may be out of date"}.`;
    const evidence = await proof(number).catch(() => null);
    if (!evidence) return `${heading} I can’t verify a ${item.pull_request ? "merge" : "fix"} in a release.`;
    const release = included(await github.releases().catch(() => []), evidence);
    const commit = `[${evidence.hash.slice(0, 9)}](<https://github.com/obliqueco/elaris/commit/${evidence.hash}>)`;
    return `${heading} The linked commit ${commit} is on main. ` +
      (release ? `It’s included in Elaris ${release.name}.` : "I can’t verify it in a published stable release.");
  }

  async function forQuery(query) {
    const numbers = [...query.matchAll(/(?:#|\/(?:issues|pull)\/|\b(?:issue|pr)\s+)(\d+)\b/gi)].map(m => Number(m[1]));
    const results = await Promise.all([...new Set(numbers)].slice(0, 3).map(status));
    return results.join("\n");
  }

  function lookup(message, question, latest) {
    const text = question.replace(/^(?:hey )?aris\b[\s,:!]*/i, "").replace(/[?!. ]+$/, "");
    if (/^(?:what (?:happened to|about|is the status of)|where is|did you (?:file|post|submit)|have you (?:filed|posted|submitted)) (?:my|that|the) (?:github )?(?:issue|report|bug)(?: yet)?$/i.test(text)) {
      const number = latest(message.author.id, message.channelId);
      return number ? status(number) : "I don’t have a confirmed issue I’m tracking for you here. I can check an issue number or draft one for you to confirm.";
    }
    const match = text.match(/^(?:is|was|has) (?:issue |pr |pull request )?#?(\d+) (?:been )?(?:fixed|released|shipped|merged|closed|open|out)(?: yet)?$/i);
    if (match && /#|\b(?:issue|pr|pull request)\b/i.test(text)) return status(Number(match[1]));
  }

  return { proof, lookup, forQuery };
}

// Remembers who filed an issue through Aris, then tells them when it closes and when the fix is released.
export function reports(github, notify, file, proof = async () => null) {
  let watched = [];
  try {
    watched = JSON.parse(readFileSync(file, "utf8"));
  } catch {}
  const save = () => { if (file) writeFileSync(file, JSON.stringify(watched), { mode: 0o600 }); };

  function add(report) {
    watched.push(report);
    save();
  }

  async function tell(report, text) {
    try {
      return await notify(report, text) !== false;
    } catch (error) {
      console.warn(`Couldn't tell a member about #${report.number}. ${error.message}`);
      // Discord's own refusals, like closed DMs, won't change. Anything else is retried next time.
      return typeof error.code === "number";
    }
  }

  async function check() {
    const drop = report => { watched = watched.filter(other => other !== report); };
    for (const report of [...watched]) {
      const item = github.get(report.number);
      if (!item) continue;
      if (item.state === "open") {
        delete report.closed;
      } else if (!report.closed) {
        const reason = { not_planned: "closed as not planned", duplicate: "closed as a duplicate" }[item.state_reason];
        const text = reason ? `#${report.number}, which you reported, was ${reason}.` :
          `GitHub says #${report.number}, which you reported, is ${item.state_reason === "completed" ? "done" : "closed"}. I’ll tell you if I can verify it in a release.`;
        if (!await tell(report, text)) continue;
        report.closed = item.closed_at ?? new Date().toISOString();
        if (reason) drop(report);
      }
      save();
    }
    const waiting = watched.filter(report => report.closed && github.get(report.number)?.state === "closed");
    if (!waiting.length) return;
    const releases = await github.releases();
    for (const report of waiting) {
      const release = included(releases, await proof(report.number).catch(() => null));
      if (release && await tell(report, `#${report.number}, which you reported, is out now in Elaris ${release.name}. Update to get it.`)) {
        drop(report);
        save();
      }
    }
  }

  const latest = (user, channel) => watched.findLast(report => report.user === user && report.channel === channel)?.number;
  return { add, check, latest };
}
