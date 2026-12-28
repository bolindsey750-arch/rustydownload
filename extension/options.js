const api = globalThis.browser ?? globalThis.chrome;
const $ = (id) => document.getElementById(id);
const COOKIE_ACCESS = { permissions: ["cookies"], origins: ["http://*/*", "https://*/*"] };

api.storage.local.get({ code: "", capture: true, cookies: false }).then(async (c) => {
  $("code").value = c.code;
  $("capture").checked = c.capture;
  $("cookies").checked = c.cookies && (await api.permissions.contains(COOKIE_ACCESS));
});

$("cookies").onchange = async () => {
  if ($("cookies").checked) {
    try {
      $("cookies").checked = await api.permissions.request(COOKIE_ACCESS);
    } catch {
      $("cookies").checked = false;
    }
  } else {
    await api.permissions.remove(COOKIE_ACCESS).catch(() => {});
  }
  await api.storage.local.set({ cookies: $("cookies").checked });
};

$("save").onclick = async () => {
  const code = $("code").value.trim();
  const [port, token] = code.split(":");
  if (!/^\d+$/.test(port || "") || !token) {
    $("status").textContent = "Paste the pairing code from Settings › Browser in rustydownload.";
    return;
  }
  await api.storage.local.set({ code, capture: $("capture").checked });
  try {
    const r = await fetch(`http://127.0.0.1:${port}/config`, { headers: { Authorization: `Bearer ${token}` } });
    $("status").textContent = r.ok ? "Connected to rustydownload." : "The pairing code was rejected.";
  } catch {
    $("status").textContent = "Saved. Start rustydownload to connect.";
  }
};
