import { quickDraft } from "./draft.mjs";

export function immediate(question, account) {
  if (/^(?:aris[,:]?\s+)?(?:codex )?usage(?: report)?[?.! ]*$/i.test(question)) {
    if (account === undefined) return "Only Theo and contributors can see the Codex usage report.";
    return account || "I haven’t received the latest Codex usage yet.";
  }
  return quickDraft(question);
}

export function followUp(question, action, now) {
  if (!action) return;
  const text = question.replace(/^(?:hey )?aris\b[\s,!:]*/i, "").replace(/[?.! ]+$/, "");
  const generic = /^(?:why(?: not| though| is that| didn['’]?t (?:you|it work))?|how come|what happened|did (?:(?:it|that) (?:work|send|go through)|you (?:do|send|post) (?:it|that))|are you sure|what went wrong)$/i;
  const subject = {
    ping: /\b(?:ping|tag|mention|notify|quiet|shush)/i,
    message: /\b(?:message|send|sent|deliver|post|quiet|shush)/i,
    feedback: /\b(?:report|feedback|send|sent|deliver|post|quiet|shush)/i,
    issue: /\b(?:issue|bug|file|publish|post|report|submit|draft|github)/i,
  }[action.kind];
  if (!generic.test(text) && !(subject?.test(text) &&
    /^(?:why (?:did|didn['’]?t|can['’]?t|couldn['’]?t|won['’]?t|is|are|was)|did (?:you|it)|have you|was (?:it|that)|what happened to|where (?:did|is)|when (?:can|does|will))\b/i.test(text))) return;
  if (action.until) {
    const ended = now >= action.until;
    return `I didn’t send anything because the destination was in its 30-minute quiet period until <t:${Math.ceil(action.until / 1000)}:T>. ` +
      (ended ? "That period has ended. Ask again to send it." : "I won’t retry automatically.");
  }
  return action.detail;
}
