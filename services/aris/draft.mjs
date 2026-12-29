import { validate } from "../feedback/worker.mjs";

const version = /(?<![\w.])v?(\d+\.\d+\.\d+)(?:-([a-z0-9]+(?:[.-][a-z0-9]+)*)|[ \t]+\(?((?:dev|nightly|alpha|beta|rc)(?:[ .-]?\d+)?)\)?)?(?![\w-]|\.\d)/i;
const platform = /\b(mac(?:[ \t]?os|book)?|os x|linux|ubuntu|fedora|debian|arch linux|windows)\b/i;
const filing = /\b(?:make|create|open|raise|file|post|submit|log|draft|report)\b.{0,45}\b(?:issues?|bug|report|suggestion|feature request|github)\b/i;
const reference = /\b(?:above|earlier|previous|what(?:ever)? .{1,50}(?:said|told|suggested|proposed|asked)|(?:this|that|their|those|these|both) (?:ideas?|features?|requests?|suggestions?|proposals?))\b/i;
export function sharedProposal(text) {
  return filing.test(text) && /\b(?:feature requests?|suggestions?)\b/i.test(text) ||
    reference.test(text) && /\b(?:file|raise|requests?|draft|create|make|submit|open|issue|github|propos\w*|suggest\w*)\b/i.test(text);
}
export const sensitive = /\b(?:security (?:issue|bug|flaw|report|vuln)|vulnerabilit\w*|exploit|credential leak|private key|api[ _-]?key|access token|CVE-\d+|remote code execution|xss|rce|csrf)\b/i;
const privateReport = "Please report security problems privately: <https://github.com/obliqueco/elaris/security/advisories/new>.";

export function release(text) {
  const match = text.match(version);
  if (!match || match[0] !== text) return;
  const suffix = (match[2] ?? match[3])?.toLowerCase().replace(/ /g, ".");
  return suffix ? `${match[1]}-${suffix}` : match[1];
}

function system(value) {
  return /^mac|^os x/i.test(value) ? "macos" : /^windows$/i.test(value) ? "windows" : "linux";
}

function supplied(text, pattern, convert, proposed) {
  const values = new Set([...text.matchAll(new RegExp(pattern, "gi"))].map(([raw]) => convert(raw)));
  if (values.size === 1) return [...values][0];
  if (values.has(proposed)) return proposed;
}

export function reportedSetup(text) {
  const systemText = text.replace(/\bwindows\b/g, "");
  return { os: supplied(systemText, platform, system), version: supplied(text, version, release) };
}

export function draft(fields, said, current = said) {
  if (sensitive.test(`${current}\n${fields?.title}\n${fields?.description}`)) return privateReport;
  if (fields?.kind === "suggestion") {
    const { kind, title, description } = fields;
    const report = validate({ kind, title, description, public: true });
    return report ? { report } : "What should the feature do?";
  }
  const versionText = typeof fields?.version === "string" ? release(fields.version.trim()) : undefined;
  const requestedOS = typeof fields?.os === "string" && platform.test(fields.os) ? system(fields.os) : undefined;
  const build = supplied(current, version, release, versionText) ?? supplied(said, version, release, versionText);
  const os = supplied(current, platform, system, requestedOS) ?? supplied(said, platform, system, requestedOS);
  const missing = [!build && "the exact version from Settings → About", !os && "your OS"].filter(Boolean);
  if (missing.length) return `Can you share ${missing.join(" and ")}?`;
  const report = validate({ ...fields, version: build, os, public: true });
  if (!report) return `I have ${os === "macos" ? "macOS" : os} ${build}. What should the issue say?`;
  return { report };
}

export function quickDraft(question) {
  const lines = question.trim().split(/\n+/).map(line => line.trim()).filter(Boolean);
  if (!filing.test(lines[0] ?? "")) return;
  if (sensitive.test(question)) return privateReport;
  if (lines.length < 2 || lines[0].length > 100 || /[?:]|\b(?:don['’]?t|do not|never|how (?:can|do|to))\b/i.test(lines[0])) return;
  const details = lines.slice(1);
  const metadata = details.filter(line => !line.replace(version, "").replace(platform, "")
    .replace(/\b(?:os|platform|version|elaris|on)\b/gi, "").replace(/[\s,:|/-]/g, ""));
  const description = details.filter(line => !metadata.includes(line)).join("\n");
  const kind = /\b(?:bugs?|feature requests?|suggestions?)\b/i.exec(lines[0])?.[0];
  const suggestion = kind && !/^bug/i.test(kind);
  if (suggestion && reference.test(question)) return;
  if (!suggestion && (!metadata.some(line => version.test(line)) || !metadata.some(line => platform.test(line))) ||
      description.length < 10 || description.length > 500 || /<@|@everyone|@here|https?:\/\/|\S+@\S+\.\S+/.test(description)) return;
  const title = description.split("\n")[0].slice(0, 100).toWellFormed();
  return draft({ kind: suggestion ? "suggestion" : "bug", title, description }, metadata.join("\n"));
}
