const api = globalThis.browser ?? globalThis.chrome;
const COOKIE_ACCESS = { permissions: ["cookies"], origins: ["http://*/*", "https://*/*"] };

async function config() {
  const c = await api.storage.local.get({ code: "", capture: true, cookies: false });
  const [port, token] = c.code.split(":");
  return { port, token, capture: c.capture, cookies: c.cookies };
}

async function call(path, body) {
  const { port, token } = await config();
  if (!port || !token) throw new Error("not paired");
  const r = await fetch(`http://127.0.0.1:${port}${path}`, {
    method: body ? "POST" : "GET",
    headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
    body: body ? JSON.stringify(body) : undefined,
    signal: AbortSignal.timeout(5000),
  });
  if (!r.ok) throw new Error(`rustydownload answered ${r.status}`);
  return r.json();
}

async function cookiesFor(url) {
  try {
    const { cookies } = await config();
    if (!cookies || !/^https?:/i.test(url) || !(await api.permissions.contains(COOKIE_ACCESS))) return "";
    const list = await api.cookies.getAll({ url });
    return list.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return "";
  }
}

async function send(url, extra = {}) {
  return call("/add", {
    url,
    cookies: await cookiesFor(url),
    userAgent: navigator.userAgent,
    ...extra,
  });
}

api.runtime.onInstalled.addListener(async () => {
  await api.contextMenus.removeAll();
  api.contextMenus.create({ id: "rd-link", title: "Download with rustydownload", contexts: ["link", "video", "audio", "image"] });
  api.contextMenus.create({ id: "rd-page", title: "Open this page in rustydownload", contexts: ["page"] });
});

api.contextMenus.onClicked.addListener((info) => {
  const url = info.linkUrl || info.srcUrl || info.pageUrl;
  if (url) send(url, { force: true, referrer: info.pageUrl || "", page: info.pageUrl || "" }).catch(() => {});
});

const MIME_EXT = {
  "application/zip": "zip", "application/x-zip-compressed": "zip", "application/x-7z-compressed": "7z",
  "application/vnd.rar": "rar", "application/x-rar-compressed": "rar", "application/x-msdownload": "exe",
  "application/x-msi": "msi", "application/pdf": "pdf", "application/x-bittorrent": "torrent",
  "video/mp4": "mp4", "video/webm": "webm", "video/x-matroska": "mkv", "audio/mpeg": "mp3",
};

function nameOf(url) {
  try {
    const u = new URL(url);
    // Signed storage links often carry the real file name in a query parameter.
    for (const v of u.searchParams.values()) {
      const m = /filename\*?=(?:UTF-8'')?"?([^";]+)"?/i.exec(v);
      if (m) return decodeURIComponent(m[1]);
    }
    return decodeURIComponent(u.pathname.split("/").filter(Boolean).pop() || "");
  } catch {
    return "";
  }
}

const hasExt = (n) => /\.[a-z0-9]{1,8}$/i.test(n);

function fileName(item) {
  const given = (item.filename || "").split(/[\\/]/).pop();
  if (given && hasExt(given)) return given;
  for (const u of [item.finalUrl, item.url]) {
    const n = u ? nameOf(u) : "";
    if (hasExt(n)) return n;
  }
  const ext = MIME_EXT[(item.mime || "").toLowerCase()];
  const base = given || nameOf(item.url) || "download";
  return ext ? `${base}.${ext}` : base;
}

async function capture(item) {
  const url = item.finalUrl || item.url;
  if (!/^https?:/i.test(url) || item.state !== "in_progress" || item.incognito || item.byExtensionId) return false;
  const { capture, token } = await config();
  if (!capture || !token) return false;
  try {
    // With the site's cookies the original link keeps working after a signed redirect expires.
    const link = (await cookiesFor(item.url)) && /^https?:/i.test(item.url) ? item.url : url;
    const res = await send(link, {
      originalUrl: link === url ? item.url : url,
      filename: fileName(item),
      mime: item.mime || "",
      size: item.fileSize > 0 ? item.fileSize : item.totalBytes > 0 ? item.totalBytes : 0,
      referrer: item.referrer || "",
      page: item.referrer || "",
    });
    if (!res.accepted) return false;
  } catch {
    // rustydownload is not running: let the browser keep the download.
    return false;
  }
  await api.downloads.cancel(item.id).catch(() => {});
  await api.downloads.erase({ id: item.id }).catch(() => {});
  return true;
}

if (api.downloads.onDeterminingFilename) {
  // Holding this event keeps the browser's save dialog closed until the app has answered.
  api.downloads.onDeterminingFilename.addListener((item, suggest) => {
    capture(item).then((taken) => {
      if (!taken) suggest();
    }, () => suggest());
    return true;
  });
} else {
  api.downloads.onCreated.addListener((item) => {
    capture(item);
  });
}
