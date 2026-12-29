import { spawn } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

export const codexHome = () => process.env.ARIS_CODEX_HOME || join(homedir(), ".codex-aris");
const inherited = ["PATH", "HOME", "USER", "TMPDIR", "SSL_CERT_FILE"];

// Describes the account's Codex limits, like "5-hour limit: 12% used, resets in 2h 5m".
export function usageText(windows, now = Date.now()) {
  return windows.map(({ usedPercent, windowDurationMins: length, resetsAt }) => {
    const left = Math.max(0, Math.round((resetsAt * 1000 - now) / 60_000));
    const [days, hours, minutes] = [Math.floor(left / 1440), Math.floor(left / 60) % 24, left % 60];
    const name = length === 10_080 ? "Weekly" : length % 60 ? `${length}-minute` : `${length / 60}-hour`;
    return `${name} limit: ${usedPercent}% used, resets in ${days ? `${days}d ${hours}h` : hours ? `${hours}h ${minutes}m` : `${minutes}m`}`;
  }).join("\n");
}

export function codex({ command = "codex", args = ["app-server"], timeout = 12_000, cwd = mkdtempSync(join(tmpdir(), "aris-")), home = codexHome(), hosted } = {}) {
  if (hosted && (command !== "/usr/bin/sandbox-exec" || !["image", "search"].includes(hosted))) throw new Error("Hosted tools need a sandbox");
  const env = Object.fromEntries(inherited.filter(name => process.env[name]).map(name => [name, process.env[name]]));
  if (hosted) env.TMPDIR = cwd;
  env.CODEX_HOME = home;
  let server, stopped = false;
  const servers = new Set();

  function start() {
    const child = spawn(command, args, { cwd, env, stdio: ["pipe", "pipe", "ignore"] });
    const calls = new Map();
    const turns = new Map();
    let nextId = 0;
    const send = message => child.stdin.write(`${JSON.stringify(message)}\n`);
    const call = (method, params) => new Promise((resolve, reject) => {
      if (stopped || current.closed) return reject(new Error("Codex stopped"));
      const id = ++nextId;
      calls.set(id, { resolve, reject });
      send({ id, method, params });
    });
    const current = { child, call, turns, active: 0, retired: false, closed: false };
    servers.add(current);
    current.stop = () => {
      current.closed = true;
      if (server === current) server = undefined;
      for (const { reject } of [...calls.values(), ...turns.values()]) reject(new Error("Codex stopped"));
      calls.clear();
      turns.clear();
    };
    const exited = () => { current.stop(); servers.delete(current); };
    child.once("error", exited);
    child.once("exit", exited);
    child.stdin.on("error", () => { current.stop(); child.kill(); });
    createInterface({ input: child.stdout }).on("line", line => {
      const { id, method, params, result, error } = JSON.parse(line);
      if (method && id !== undefined) {
        send({ id, error: { code: -32601, message: "Not supported" } });
      } else if (id !== undefined) {
        const pending = calls.get(id);
        calls.delete(id);
        if (error) pending?.reject(new Error("Codex rejected the request"));
        else pending?.resolve(result);
      } else {
        const turn = turns.get(params?.threadId);
        if (method === "item/completed" && params.item.type === "agentMessage") {
          if (turn) turn.text = params.item.text;
        } else if (method === "item/completed" && params.item.type === "imageGeneration") {
          if (turn && params.item.result) turn.picture = params.item;
        } else if (method === "item/completed" && params.item.type === "webSearch") {
          if (turn) turn.searched = true;
        } else if (method === "turn/completed" && turn) {
          if (params.turn.status !== "completed") turn.reject(new Error(`Codex turn failed: ${JSON.stringify(params.turn.error?.codexErrorInfo ?? "unknown")}`));
          else if (hosted === "search" && !turn.searched) turn.reject(new Error("No web search completed"));
          else turn.resolve(hosted === "image" ? turn.picture : turn.text);
        }
      }
    });
    current.ready = call("initialize", {
      clientInfo: { name: "elaris-aris", version: "1" },
      capabilities: { experimentalApi: true },
    }).then(() => send({ method: "initialized" }));
    return current;
  }

  async function ask({ rules, notes, effort, history, question, images = [], outputSchema }, { call, turns, ready }) {
    await ready;
    const started = await call("thread/start", {
      model: "gpt-6-luna",
      cwd,
      ephemeral: true,
      ...hosted ? { useSearchMcp: false } : { isolatedDynamicTools: true },
      environments: [],
      sandbox: "read-only",
      approvalPolicy: "never",
      serviceTier: "default",
      baseInstructions: rules,
      developerInstructions: notes,
    });
    const threadId = started.thread.id;
    try {
      // Older Codex versions ignore this option and would give Discord members a shell.
      if (!hosted && started.isolatedDynamicTools !== true) throw new Error("Codex is not isolated");
      if (history.length) {
        await call("thread/inject_items", {
          threadId,
          items: history.map(({ role, content }) => ({
            type: "message", role, content: [{ type: role === "user" ? "input_text" : "output_text", text: content }],
          })),
        });
      }
      const answer = new Promise((resolve, reject) => turns.set(threadId, { resolve, reject }));
      const [text] = await Promise.all([
        answer,
        call("turn/start", { threadId, effort, outputSchema, input: [
          ...images.map(url => ({ type: "image", url })), { type: "text", text: question },
        ] }),
      ]);
      return text;
    } finally {
      turns.delete(threadId);
      call("thread/unsubscribe", { threadId }).catch(() => {});
    }
  }

  function retire(current) {
    if (server === current) server = undefined;
    current.retired = true;
    if (!current.active) current.child.kill();
  }

  async function attempt(request, execute = ask) {
    if (stopped) throw new Error("Codex stopped");
    const current = server ??= start();
    current.active++;
    let timer;
    const expired = new Promise((_, reject) => {
      timer = setTimeout(() => {
        reject(new Error("Codex timed out"));
        retire(current);
      }, request.timeout ?? timeout);
    });
    try {
      return await Promise.race([execute(request, current), expired]);
    } finally {
      clearTimeout(timer);
      // One stuck reply mustn't cut off the others still running on the same server.
      if (--current.active === 0 && current.retired) current.child.kill();
    }
  }

  const run = request => attempt(request).catch(error => {
    if (stopped || hosted || error.message !== "Codex timed out") throw error;
    return attempt(request);
  });
  // The ChatGPT account's Codex limits, usually one for five hours and one for the week.
  run.usage = () => attempt({}, async (_, { ready, call }) => {
    await ready;
    const { rateLimits } = await call("account/rateLimits/read");
    const windows = [rateLimits?.primary, rateLimits?.secondary].filter(Boolean);
    if (!windows.length) throw new Error("Codex returned no usage windows");
    return windows;
  });
  // A fresh start picks up a new sign-in, which a running server ignores.
  run.restart = () => { if (!stopped && server) retire(server); };
  run.stop = () => {
    stopped = true;
    for (const current of servers) {
      current.stop();
      current.child.kill();
    }
  };
  return run;
}
