const api = globalThis.browser ?? globalThis.chrome;

async function config() {
  const c = await api.storage.local.get({ code: "", capture: true });
  const [port, token] = c.code.split(":");
  return { port, token, capture: c.capture };
}

async function call(path, body) {
  const { port, token } = await config();
  if (!port || !token) throw new Error("not paired");
  const r = await fetch(`http://127.0.0.1:${port}${path}`, {
    method: body ? "POST" : "GET",
    headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
    body: body ? JSON.stringify(body) : undefined,
  });
  if (!r.ok) throw new Error(`rustydownload answered ${r.status}`);
  return r.json();
}

async function cookiesFor(url) {
  try {
    const list = await api.cookies.getAll({ url });
    return list.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return "";
  }
}

async function send(url, extra = {}) {
  return call("/add", {
    url,
    cookies: url.startsWith("http") ? await cookiesFor(url) : "",
    userAgent: navigator.userAgent,
    ...extra,
  });
}

api.runtime.onInstalled.addListener(() => {
  api.contextMenus.create({ id: "rd-link", title: "Download with rustydownload", contexts: ["link", "video", "audio", "image"] });
  api.contextMenus.create({ id: "rd-page", title: "Open this page in rustydownload", contexts: ["page"] });
});

api.contextMenus.onClicked.addListener((info) => {
  const url = info.linkUrl || info.srcUrl || info.pageUrl;
  if (url) send(url, { force: true, referrer: info.pageUrl || "", page: info.pageUrl || "" }).catch(() => {});
});

api.downloads.onCreated.addListener(async (item) => {
  const url = item.finalUrl || item.url;
  if (!/^https?:/i.test(url) || item.state !== "in_progress") return;
  const { capture, token } = await config();
  if (!capture || !token) return;
  try {
    const res = await send(url, {
      filename: item.filename || "",
      size: item.fileSize > 0 ? item.fileSize : item.totalBytes > 0 ? item.totalBytes : 0,
      referrer: item.referrer || "",
      page: item.referrer || "",
    });
    if (res.accepted) {
      await api.downloads.cancel(item.id);
      await api.downloads.erase({ id: item.id });
    }
  } catch {
    // rustydownload is not running: let the browser keep the download.
  }
});
