const types = ["image/png", "image/jpeg", "image/webp", "image/gif"];
const longest = 1600;

export function pictures(message) {
  return [...message.attachments?.values() ?? []].filter(file => types.includes(file.contentType?.split(";")[0])).slice(0, 3);
}

// Discord's links expire and identify the channel, so the model gets the picture itself, resized by Discord's proxy.
export async function load(files, request = fetch) {
  const loaded = await Promise.all(files.map(async ({ proxyURL, width, height }) => {
    try {
      const url = new URL(proxyURL);
      if (url.origin !== "https://media.discordapp.net" || url.username || url.password) return null;
      const scale = Math.min(1, longest / Math.max(width, height));
      url.searchParams.set("format", "webp");
      url.searchParams.set("width", Math.round(width * scale));
      url.searchParams.set("height", Math.round(height * scale));
      const response = await request(url, { redirect: "error", signal: AbortSignal.timeout(6000) });
      if (!response.ok || response.headers.get("content-type") !== "image/webp") return null;
      return `data:image/webp;base64,${Buffer.from(await response.arrayBuffer()).toString("base64")}`;
    } catch {
      return null;
    }
  }));
  return loaded.filter(Boolean);
}
