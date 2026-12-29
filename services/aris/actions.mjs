import { quickDraft } from "./draft.mjs";

export function capabilities({ down, issues, channels, owner, web, draws, speaks, remembers, history }) {
  const issue = issues ? "I can draft a public GitHub issue from a feature idea. For bugs, include your OS, Elaris version and what happened. Only you can post it by confirming the preview. You can also use `/issue`." : "Issue previews aren’t available here.";
  const search = web && !down ? "I can search the live web for public information and link sources." : "Live web search isn’t available here right now.";
  const delivery = !channels ? "Channel delivery isn’t available here." : owner ?
    "You can ask me to ping you or post a message in another enabled channel." + (down ? "" : " I can also triage public feedback into issue drafts.") :
    "Only the server owner can request a ping, cross-channel post or issue triage.";
  const help = [
    down ? "Chat is offline. Local commands still work." :
      "I can answer Elaris questions, inspect screenshots and check public issues, PRs and source.",
    history && !down && "I can look back through permitted messages and summarise feedback.",
    issue, search, delivery, !down && draws && "I can make pictures.", !down && speaks && "I can send voice notes.",
    !down && remembers && "I can remember your Elaris setup.",
    "Say `Aris shush` for 30 minutes of quiet.",
  ].filter(Boolean).join(" ");
  return { issue, search, delivery, help };
}

export function about(question, tools, prior) {
  const text = question.replace(/^(?:hey )?aris\b[\s,:!]*/i, "").replace(/[?!. ]+$/, "");
  if (/^(?:what (?:can you do|are your capabilities|tools (?:do you have|can you use))|help|list your (?:tools|capabilities))(?: here| now)?$/i.test(text)) return tools.help;
  if (/^(?:can|could|can['’]?t) you (?:actually |still |even )?(?:file|open|create|make|submit|raise) (?:an? )?(?:github )?(?:issues?|bugs?|bug reports?)(?: (?:on github|for me|here))?$/i.test(text)) return tools.issue;
  if (/^(?:can you|do you have access to) (?:actually )?(?:search |browse )?(?:the )?(?:web|internet|web search)$/i.test(text)) return tools.search;
  if (/^(?:can you|are you able to) (?:ping (?:people|users)|(?:post|send)(?: a)? messages? (?:in|to) other channels)$/i.test(text)) return tools.delivery;
  if (/^(?:why (?:didn['’]?t|couldn['’]?t) you|did you|have you) (?:actually )?(?:ping(?:ed)? me|(?:sen[dt]|post(?:ed)?) (?:it|that|the (?:message|report)))\b/i.test(text)) {
    return "I don’t have a delivery confirmation for that request here. I can’t verify what happened.";
  }
  if (!/^(?:sources?|(?:what|which) (?:sources? )?did you (?:actually |just |really )?(?:check|look up|search|read|use)|where did you get (?:that|this|your information)(?: from)?|did you (?:actually |really )?(?:search|check|read|look at)(?: (?:the )?(?:web|internet|github|source|chat|history|docs|messages))?)$/i.test(text)) return;
  if (!prior) return "I don’t have a record of a previous answer to you here.";
  const { checks = [] } = prior;
  const detail = checks.length ? `For that answer I checked: ${checks.join("; ")}.` : "I didn’t record a lookup for that answer.";
  return checks.some(check => check.startsWith("live web search")) ? detail : `${detail} No verified live web search.`;
}

export function immediate(question, account) {
  if (/^(?:aris[,:]?\s+)?(?:codex )?usage(?: report)?[?.! ]*$/i.test(question)) {
    if (account === undefined) return "Only Theo and contributors can see the Codex usage report.";
    return account || "I haven’t received the latest Codex usage yet.";
  }
  return quickDraft(question);
}

export function followUp(question, action, now, adjacent = true) {
  if (!action) return;
  const text = question.replace(/^(?:hey )?aris\b[\s,!:]*/i, "").replace(/[?.! ]+$/, "");
  const generic = /^(?:why(?: not| though| is that| didn['’]?t (?:you|it work))?|how come|what happened|did (?:(?:it|that) (?:work|send|go through)|you (?:do|send|post) (?:it|that))|are you sure|what went wrong)$/i;
  const subject = {
    ping: /\b(?:ping|tag|mention|notify|quiet|shush)/i,
    message: /\b(?:message|send|sent|deliver|post|quiet|shush)/i,
    feedback: /\b(?:report|feedback|send|sent|deliver|post|quiet|shush)/i,
    issue: /\b(?:issue|bug|file|publish|post|report|submit|draft|github)/i,
  }[action.kind];
  if (!(adjacent && generic.test(text)) && !(subject?.test(text) &&
    /^(?:why (?:did|didn['’]?t|can['’]?t|couldn['’]?t|won['’]?t|is|are|was)|did (?:you|it)|have you|was (?:it|that)|what happened to|where (?:did|is)|when (?:can|does|will))\b/i.test(text))) return;
  if (action.until) {
    const ended = now >= action.until;
    return `I didn’t send anything because ${action.destination ? `#${action.destination}` : "the destination"} was in its 30-minute quiet period until <t:${Math.ceil(action.until / 1000)}:T>. ` +
      (ended ? "That period has ended. Ask again to send it." : "I won’t retry automatically.");
  }
  return action.detail;
}
