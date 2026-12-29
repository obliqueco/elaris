import { readFileSync, writeFileSync } from "node:fs";
import { terms, words } from "./words.mjs";

const repo = "https://api.github.com/repos/obliqueco/elaris";
const first = `${repo}/issues?state=all&per_page=100&sort=updated&direction=desc`;

function closingNumbers(text) {
  const linked = text.matchAll(/^(?:[-*]\s+)?(?:fix(?:es|ed)?|close[sd]?|resolve[sd]?)\s+(?:(?:obliqueco\/elaris)?#|https:\/\/github\.com\/obliqueco\/elaris\/issues\/)(\d+)\b/gim);
  return [...new Set([...linked].map(match => Number(match[1])))];
}

export function closes(text, number) {
  return closingNumbers(text).includes(number);
}

function status(item) {
  if (item.pull_request?.merged_at) return `merged ${item.pull_request.merged_at.slice(0, 10)}`;
  if (item.state === "open") return item.draft ? "open draft" : "open";
  return `closed${item.state_reason === "not_planned" ? " as not planned" : ""}${item.closed_at ? ` ${item.closed_at.slice(0, 10)}` : ""}`;
}

function line(item) {
  const about = [item.created_at && `opened ${item.created_at.slice(0, 10)}${item.pull_request || !item.author ? "" : ` by ${item.author}`}`, ...item.labels ?? []];
  const extra = about.filter(Boolean).join(", ");
  return `#${item.number} ${item.pull_request ? `PR${item.author ? ` by ${item.author}` : ""}` : "issue"}, ${status(item)}: ${item.title}${extra ? ` (${extra})` : ""}`;
}

export function tracker(request = fetch, file) {
  let items = new Map();
  let since;
  let heldUntil = 0;
  let checked = 0;
  let quota = { left: Infinity, reset: 0 };
  let syncing;
  let listed = { time: 0, releases: [] };
  // Restarting continues from the saved copy instead of downloading everything again.
  try {
    const saved = JSON.parse(readFileSync(file, "utf8"));
    items = new Map(saved.items.map(item => [item.number, item]));
    // Copies saved before dates and labels were kept are downloaded again.
    since = saved.items.every(item => "created_at" in item && (!item.pull_request || Array.isArray(item.closingNumbers))) ? saved.since : undefined;
    if (since) checked = Date.parse(since) + 60_000;
  } catch {}

  async function get(url) {
    // Without a token, GitHub only returns what the public can already see.
    const response = await request(url, {
      headers: { Accept: "application/vnd.github+json", "User-Agent": "Elaris-Aris" },
      signal: AbortSignal.timeout(15000),
    });
    const left = response.headers.get("x-ratelimit-remaining");
    if (left) quota = { left: Number(left), reset: Number(response.headers.get("x-ratelimit-reset")) * 1000 };
    if (response.status === 403 || response.status === 429) {
      const reset = Number(response.headers.get("x-ratelimit-reset")) * 1000;
      const retry = Date.now() + Number(response.headers.get("retry-after")) * 1000;
      heldUntil = Math.max(reset, retry, Date.now() + 60_000);
      throw new Error(`GitHub's limit is used up until ${new Date(heldUntil).toISOString()}`);
    }
    if (!response.ok) throw new Error(`GitHub returned ${response.status}`);
    return response;
  }

  // Newest first. GitHub dates a release by the commit it was built from.
  async function releases() {
    if (Date.now() < heldUntil || Date.now() - listed.time < 5 * 60_000) return listed.releases;
    const list = await (await get(`${repo}/releases?per_page=20`)).json();
    listed = { time: Date.now(), releases: list.filter(release => !release.draft).map(release => ({
      name: release.tag_name.replace(/^v/, ""), built: release.created_at, published: release.published_at,
      prerelease: release.prerelease, body: release.body ?? "", url: release.html_url,
    })) };
    return listed.releases;
  }

  const latest = () => listed.releases.find(release => !release.prerelease);
  const index = new WeakMap();

  function sync() {
    if (Date.now() < heldUntil) return Promise.resolve();
    syncing ??= download().finally(() => { syncing = undefined; });
    return syncing;
  }

  // Catches up right before an answer. GitHub allows 60 requests an hour, so the last ones are kept for the regular checks.
  async function refresh() {
    if (Date.now() - checked < 60_000 || (quota.left <= 15 && Date.now() < quota.reset)) return;
    await sync();
  }

  async function download() {
    const began = Date.now();
    const started = new Date(began - 60_000).toISOString();
    let url = since ? `${first}&since=${since}` : first;
    while (url) {
      const response = await get(url);
      for (const { number, title, body, state, state_reason, draft, created_at, closed_at, pull_request, user, labels } of await response.json()) {
        items.set(number, {
          number, title: title.slice(0, 200), body: (body ?? "").slice(0, 3000), state, state_reason, draft, closed_at, author: user?.login ?? null,
          created_at: created_at ?? null, labels: labels?.map(({ name }) => name) ?? [],
          pull_request: pull_request && { merged_at: pull_request.merged_at },
          ...(pull_request ? { closingNumbers: closingNumbers(body ?? "") } : {}),
        });
      }
      url = response.headers.get("link")?.match(/<(https:\/\/api\.github\.com\/[^>]+)>; rel="next"/)?.[1];
    }
    since = started;
    checked = began;
    if (file) writeFileSync(file, JSON.stringify({ since, items: [...items.values()] }));
  }

  function matches(query, count = 6) {
    const wanted = terms(query);
    return [...items.values()].map(item => {
      if (!index.has(item)) index.set(item, { title: words(item.title), body: words(item.body) });
      const { title, body } = index.get(item);
      return { item, score: wanted.reduce((sum, term) => sum + (title.has(term) ? 4 : 0) + Number(body.has(term)), 0) };
    }).filter(match => match.score >= 4).sort((a, b) => b.score - a.score || b.item.number - a.item.number)
      .slice(0, count).map(match => match.item);
  }

  function search(query, { compact = false } = {}) {
    if (!items.size) return "GitHub issues and pull requests aren't loaded right now.";
    const all = [...items.values()].sort((a, b) => b.number - a.number);
    const named = [...query.matchAll(/(?:#|\/(?:issues|pull)\/|\b(?:issue|pr)\s+)(\d+)/gi)]
      .map(match => items.get(Number(match[1]))).filter(Boolean);
    const details = [...new Set([...named.slice(0, 3), ...matches(query)])].map(item =>
      `${line(item)}\n${item.body.slice(0, named.includes(item) ? 1500 : 300)}`);
    if (compact) return details.slice(0, 3).join("\n");
    const openPulls = all.filter(item => item.state === "open" && item.pull_request);
    const openIssues = all.filter(item => item.state === "open" && !item.pull_request);
    const today = all.filter(item => !item.pull_request && item.created_at?.slice(0, 10) === new Date().toISOString().slice(0, 10));
    const minutes = Math.round((Date.now() - checked) / 60_000);
    return [
      ...checked ? [`Checked on GitHub ${minutes < 1 ? "just now" : `${minutes} minute${minutes === 1 ? "" : "s"} ago`}.`] : [],
      "## Best matches", ...details,
      `## All ${openPulls.length} open pull requests, newest first${openPulls.length > 40 ? " (only 40 listed)" : ""}`, ...openPulls.slice(0, 40).map(line),
      `## All ${openIssues.length} open issues, newest first${openIssues.length > 100 ? " (only 100 listed)" : ""}`, ...openIssues.slice(0, 100).map(line),
      ...all.every(item => item.created_at) ? [`## All ${today.length} issues opened today, open or closed`, ...today.map(line)] : [],
      "## Recently closed issues", ...all.filter(item => !item.pull_request && item.closed_at)
        .sort((a, b) => b.closed_at.localeCompare(a.closed_at)).slice(0, 15).map(line),
      "## Recently merged", ...all.filter(item => item.pull_request?.merged_at)
        .sort((a, b) => b.pull_request.merged_at.localeCompare(a.pull_request.merged_at)).slice(0, 15).map(line),
    ].join("\n");
  }

  return { sync, refresh, search, matches, releases, latest, get: number => items.get(number),
    current: () => items.size > 0 && Date.now() - checked < 10 * 60_000,
    closing: number => [...items.values()].filter(item => item.pull_request?.merged_at && item.closingNumbers?.includes(number)),
    openPulls: () => [...items.values()].filter(item => item.pull_request && item.state === "open").sort((a, b) => b.number - a.number) };
}
