const api = globalThis.browser ?? globalThis.chrome;
const $ = (id) => document.getElementById(id);

api.storage.local.get({ code: "", capture: true }).then((c) => {
  $("code").value = c.code;
  $("capture").checked = c.capture;
});

$("save").onclick = async () => {
  const code = $("code").value.trim();
  await api.storage.local.set({ code, capture: $("capture").checked });
  const [port, token] = code.split(":");
  try {
    const r = await fetch(`http://127.0.0.1:${port}/config`, { headers: { Authorization: `Bearer ${token}` } });
    $("status").textContent = r.ok ? "Connected to rustydownload." : "The pairing code was rejected.";
  } catch {
    $("status").textContent = "Saved. Start rustydownload to connect.";
  }
};
