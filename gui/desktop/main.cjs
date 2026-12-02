const { app, BrowserWindow, dialog, session } = require("electron");
const { readFileSync } = require("node:fs");
const path = require("node:path");

function serverOrigin() {
  const localPort = process.argv.find(arg => arg.startsWith("--local-port="));
  if (localPort) {
    const port = Number(localPort.slice("--local-port=".length));
    if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error("Invalid local port");
    return `http://127.0.0.1:${port}`;
  }
  if (!app.isPackaged && process.argv.includes("--local")) {
    const config = JSON.parse(readFileSync(path.join(__dirname, "../../config.json"), "utf8"));
    return new URL(`http://127.0.0.1:${config.port}`).origin;
  }
  return "https://TSUKI_HOST";
}

async function openChat() {
  const origin = serverOrigin();
  const allowed = new Set([origin]);
  if (origin.startsWith("https:")) allowed.add("https://AUTH_HOST");

  const window = new BrowserWindow({
    title: "Tsuki", width: 700, height: 250, minWidth: 320, minHeight: 200,
    transparent: true, frame: false, alwaysOnTop: true, autoHideMenuBar: true,
    icon: path.join(__dirname, "icon.png"),
    webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false },
  });
  const guard = event => {
    if (!allowed.has(new URL(event.url).origin)) event.preventDefault();
  };
  window.webContents.on("will-navigate", guard);
  window.webContents.on("will-redirect", guard);
  window.webContents.setWindowOpenHandler(() => ({ action: "deny" }));
  window.webContents.on("did-fail-load", async (_event, code, description, _url, mainFrame) => {
    if (!mainFrame || code === -3 || window.isDestroyed()) return;
    console.error("Tsuki navigation failed", code, description);
    const { response } = await dialog.showMessageBox(window, {
      message: "接続できなかった", buttons: ["再接続", "閉じる"], cancelId: 1,
    });
    if (window.isDestroyed()) return;
    if (response === 0) load();
    else window.close();
  });
  function load() {
    window.loadURL(origin + "/gui").catch(error => console.error("Tsuki load failed", error.message));
  }
  load();
}

app.whenReady().then(() => {
  session.defaultSession.setPermissionRequestHandler((_contents, _permission, answer) => answer(false));
  session.defaultSession.setPermissionCheckHandler(() => false);
  return openChat();
}).catch(error => { console.error(error); app.exit(1); });
app.on("window-all-closed", () => app.quit());
