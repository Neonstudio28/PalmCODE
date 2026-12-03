// Palm Agent: Palm's agent in the right-hand side bar of Palm IDE.
//
// Each message runs one turn of OpenCode (`opencode run --format json`) in
// the workspace, continuing the same OpenCode session, exactly as Palm
// itself drives it. The panel shows the turn as Palm does: a status line
// that can unfold the agent's thinking, the tools it used, and the reply.

"use strict";

const vscode = require("vscode");
const cp = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

const VIEWS = ["palm.agent", "palm.agentLegacy"];
const EDIT_TOOLS = new Set(["edit", "write", "patch", "multiedit", "apply_patch", "str_replace_editor", "create"]);

/** @param {vscode.ExtensionContext} context */
function activate(context) {
  const legacy = !supportsSecondarySidebar(vscode.version);
  vscode.commands.executeCommand("setContext", "palm.legacyLayout", legacy);
  const viewId = legacy ? "palm.agentLegacy" : "palm.agent";

  const agent = new Agent(context);
  for (const id of VIEWS) {
    context.subscriptions.push(
      vscode.window.registerWebviewViewProvider(id, agent, { webviewOptions: { retainContextWhenHidden: true } })
    );
  }

  const focus = () => vscode.commands.executeCommand(`${viewId}.focus`);
  context.subscriptions.push(
    vscode.commands.registerCommand("palm.focus", async () => {
      await focus();
      agent.post({ type: "focus" });
    }),
    vscode.commands.registerCommand("palm.newChat", async () => {
      await focus();
      agent.newChat();
    }),
    vscode.commands.registerCommand("palm.stop", () => agent.stop()),
    vscode.commands.registerCommand("palm.addToChat", async () => {
      const ref = selectionReference(vscode.window.activeTextEditor);
      await focus();
      if (ref) agent.post({ type: "insert", text: ref });
      agent.post({ type: "focus" });
    }),
    vscode.commands.registerCommand("palm.openInPalm", () => {
      const root = workspaceRoot();
      if (root) cp.spawn("/usr/bin/open", ["-a", "Palm", root], { detached: true, stdio: "ignore" }).unref();
    }),
    vscode.workspace.onDidGrantWorkspaceTrust(() => agent.post(agent.state())),
    vscode.window.onDidChangeActiveTextEditor(() => agent.sendContext()),
    vscode.window.onDidChangeTextEditorSelection(() => agent.sendContext())
  );

  const status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Right, 1000);
  status.text = "$(sparkle) Palm";
  status.tooltip = "Palm agent (⌘I)";
  status.command = "palm.focus";
  status.show();
  context.subscriptions.push(status);

  const look = new Appearance();
  context.subscriptions.push(
    vscode.commands.registerCommand("palm.appearance", () => look.pick()),
    vscode.workspace.onDidChangeConfiguration((e) => look.onConfig(e))
  );

  applyFirstRunDefaults(context).then(() => look.apply(), () => {});
  if (vscode.workspace.getConfiguration("palm").get("openOnStartup", true)) {
    setTimeout(() => focus().then(undefined, () => {}), 400);
  }
}

function deactivate() {}

// ---- appearance

const THEMES = { light: "Palm Light", dark: "Palm Dark" };

/**
 * Palm's appearance: Match System, Palm Light or Palm Dark (`palm.appearance`).
 *
 * With "Match System" the editor follows macOS (window.autoDetectColorScheme)
 * between Palm Light and Palm Dark. While it does, VS Code-style editors
 * ignore `workbench.colorTheme`, which is why picking Palm Dark used to do
 * nothing on a light Mac. So a theme picked any other way also stops the
 * system following, and the theme picked is the one that shows.
 */
class Appearance {
  constructor() {
    this.applying = false;
  }

  config() {
    return vscode.workspace.getConfiguration();
  }

  async pick() {
    const current = this.config().get("palm.appearance", "system");
    const items = [
      { label: "$(color-mode) Match System", description: "Palm Light by day, Palm Dark by night", value: "system" },
      { label: "$(sun) Palm Light", value: "light" },
      { label: "$(moon) Palm Dark", value: "dark" },
    ].map((i) => ({ ...i, picked: i.value === current, detail: i.value === current ? "Current" : undefined }));
    const choice = await vscode.window.showQuickPick(items, { title: "Palm Appearance", placeHolder: "How Palm IDE looks" });
    if (choice) await this.config().update("palm.appearance", choice.value, vscode.ConfigurationTarget.Global);
  }

  /** Make the editor match `palm.appearance`. */
  async apply() {
    const mode = this.config().get("palm.appearance", "system");
    const set = (key, value) => (this.config().get(key) === value ? Promise.resolve() : this.config().update(key, value, vscode.ConfigurationTarget.Global));
    this.applying = true;
    try {
      if (mode === "system") {
        await set("workbench.preferredLightColorTheme", THEMES.light);
        await set("workbench.preferredDarkColorTheme", THEMES.dark);
        await set("window.autoDetectColorScheme", true);
      } else {
        await set("window.autoDetectColorScheme", false);
        await set("workbench.colorTheme", THEMES[mode]);
      }
    } finally {
      this.applying = false;
    }
  }

  async onConfig(e) {
    if (this.applying) return;
    if (e.affectsConfiguration("palm.appearance")) {
      await this.apply();
      return;
    }
    if (!e.affectsConfiguration("workbench.colorTheme")) return;
    // A theme picked by hand while the system was being followed.
    const picked = this.config().get("workbench.colorTheme");
    if (!this.config().get("window.autoDetectColorScheme")) {
      const mode = picked === THEMES.light ? "light" : picked === THEMES.dark ? "dark" : null;
      if (mode && this.config().get("palm.appearance") !== mode) {
        this.applying = true;
        await this.config().update("palm.appearance", mode, vscode.ConfigurationTarget.Global).then(undefined, () => {});
        this.applying = false;
      }
      return;
    }
    const kind = themeKind(picked);
    const showing = vscode.window.activeColorTheme.kind;
    const dark = showing === vscode.ColorThemeKind.Dark || showing === vscode.ColorThemeKind.HighContrast;
    if (kind && (kind === "dark") === dark) return; // already the right kind; the system choice stands
    this.applying = true;
    try {
      await this.config().update("window.autoDetectColorScheme", false, vscode.ConfigurationTarget.Global);
      const mode = picked === THEMES.light ? "light" : picked === THEMES.dark ? "dark" : null;
      if (mode) await this.config().update("palm.appearance", mode, vscode.ConfigurationTarget.Global);
    } catch {
      // settings not writable: leave things as they are
    } finally {
      this.applying = false;
    }
  }
}

/** "dark" or "light" for an installed theme's label, or null if unknown. */
function themeKind(label) {
  for (const ext of vscode.extensions.all) {
    const themes = (ext.packageJSON.contributes && ext.packageJSON.contributes.themes) || [];
    for (const t of themes) {
      if ((t.id || t.label) === label || t.label === label) {
        return t.uiTheme === "vs" || t.uiTheme === "hc-light" ? "light" : "dark";
      }
    }
  }
  return null;
}

/** The secondary side bar takes extension views from editor version 1.104 on. */
function supportsSecondarySidebar(version) {
  const [major, minor] = String(version).split(".").map((n) => parseInt(n, 10) || 0);
  return major > 1 || (major === 1 && minor >= 104);
}

/**
 * Palm's look the first time this profile runs: Palm's theme following the
 * system, a quiet start, and the agent's side bar open. Only settings the
 * user has not set are touched, and only once.
 */
async function applyFirstRunDefaults(context) {
  if (context.globalState.get("palm.defaultsApplied")) return;
  const defaults = {
    "window.autoDetectColorScheme": true,
    "workbench.preferredDarkColorTheme": "Palm Dark",
    "workbench.preferredLightColorTheme": "Palm Light",
    "workbench.colorTheme": "Palm Dark",
    "workbench.startupEditor": "none",
    "workbench.tips.enabled": false,
    "workbench.secondarySideBar.defaultVisibility": "visible",
    "workbench.layoutControl.enabled": true,
    "window.commandCenter": false,
    "workbench.activityBar.location": "top",
    "editor.fontSize": 13,
    "editor.lineHeight": 20,
    "editor.minimap.enabled": false,
    "editor.renderLineHighlight": "all",
    "editor.cursorBlinking": "smooth",
    "editor.smoothScrolling": true,
    "workbench.list.smoothScrolling": true,
    "terminal.integrated.fontSize": 12,
    "telemetry.telemetryLevel": "off",
    "chat.commandCenter.enabled": false,
    "chat.disableAIFeatures": true,
  };
  const config = vscode.workspace.getConfiguration();
  for (const [key, value] of Object.entries(defaults)) {
    const seen = config.inspect(key);
    if (seen && seen.globalValue === undefined) {
      try {
        await config.update(key, value, vscode.ConfigurationTarget.Global);
      } catch {
        // A key this editor does not know: skip it.
      }
    }
  }
  await context.globalState.update("palm.defaultsApplied", true);
  // The very first window opened before these settings existed: close the
  // editor's own welcome page so it starts as an empty editor, as it will
  // from now on.
  for (const group of vscode.window.tabGroups.all) {
    for (const tab of group.tabs) {
      if (!tab.input && tab.label === "Welcome") await vscode.window.tabGroups.close(tab).then(undefined, () => {});
    }
  }
}

function workspaceRoot() {
  const folder = vscode.workspace.workspaceFolders && vscode.workspace.workspaceFolders[0];
  return folder ? folder.uri.fsPath : os.homedir();
}

/** `src/app.ts:10-24` for the selection in `editor`, or the file alone. */
function selectionReference(editor) {
  if (!editor || editor.document.uri.scheme !== "file") return null;
  const rel = vscode.workspace.asRelativePath(editor.document.uri, false);
  const sel = editor.selection;
  if (!sel || sel.isEmpty) return `@${rel} `;
  const a = sel.start.line + 1;
  const b = sel.end.character === 0 && sel.end.line > sel.start.line ? sel.end.line : sel.end.line + 1;
  return a === b ? `@${rel}:${a} ` : `@${rel}:${a}-${b} `;
}

/** What the agent should know about the editor right now. */
function editorContext() {
  const editor = vscode.window.activeTextEditor;
  if (!editor || editor.document.uri.scheme !== "file") return null;
  const rel = vscode.workspace.asRelativePath(editor.document.uri, false);
  const sel = editor.selection;
  if (!sel || sel.isEmpty) return { file: rel, label: path.basename(rel), selection: null };
  const text = editor.document.getText(sel);
  return {
    file: rel,
    label: `${path.basename(rel)}:${sel.start.line + 1}-${sel.end.line + 1}`,
    selection: { start: sel.start.line + 1, end: sel.end.line + 1, text: text.length > 12000 ? text.slice(0, 12000) + "\n…" : text },
  };
}

/** Palm's own default model, so the IDE starts where Palm is. */
function palmModel() {
  try {
    const file = path.join(os.homedir(), "Library", "Application Support", "Palm", "settings.json");
    const settings = JSON.parse(fs.readFileSync(file, "utf8"));
    const model = settings && settings.ai && settings.ai.default_model;
    return typeof model === "string" && model.includes("/") ? model : "";
  } catch {
    return "";
  }
}

function searchPath() {
  const home = os.homedir();
  const extra = [
    path.join(home, ".opencode", "bin"),
    path.join(home, ".local", "bin"),
    path.join(home, ".bun", "bin"),
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
  ];
  return [...new Set([...(process.env.PATH || "").split(":").filter(Boolean), ...extra])].join(":");
}

function findOpencode() {
  const configured = vscode.workspace.getConfiguration("palm").get("opencodePath", "");
  if (configured && fs.existsSync(configured)) return configured;
  for (const dir of searchPath().split(":")) {
    const candidate = path.join(dir, "opencode");
    try {
      fs.accessSync(candidate, fs.constants.X_OK);
      return candidate;
    } catch {
      // keep looking
    }
  }
  return null;
}

function nonce() {
  let s = "";
  const chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
  for (let i = 0; i < 32; i++) s += chars.charAt(Math.floor(Math.random() * chars.length));
  return s;
}

/** `bash -lc 'npm test'` → `npm test`, and the useful part of a tool's input. */
function summarise(tool, input) {
  input = input || {};
  for (const key of ["command", "filePath", "file_path", "path", "pattern", "query", "url", "description", "prompt"]) {
    if (typeof input[key] === "string" && input[key]) {
      let text = input[key].split("\n")[0];
      const m = text.match(/^(?:\/bin\/)?(?:ba|z)?sh -l?c ['"](.*)['"]$/);
      if (m) text = m[1];
      if (key === "filePath" || key === "file_path" || key === "path") text = vscode.workspace.asRelativePath(text, false);
      return text.slice(0, 160);
    }
  }
  return "";
}

class Agent {
  /** @param {vscode.ExtensionContext} context */
  constructor(context) {
    this.context = context;
    /** @type {Set<vscode.WebviewView>} */
    this.views = new Set();
    const saved = context.workspaceState.get("palm.chat") || {};
    this.messages = Array.isArray(saved.messages) ? saved.messages : [];
    for (const m of this.messages) if (!m.user) m.busy = false;
    this.session = saved.session || null;
    this.model = vscode.workspace.getConfiguration("palm").get("model", "") || context.globalState.get("palm.model") || palmModel();
    this.mode = context.globalState.get("palm.mode") || "agent";
    this.attach = vscode.workspace.getConfiguration("palm").get("includeCurrentFile", true);
    this.models = [];
    this.proc = null;
    this.flushTimer = null;
    this.loadModels();
  }

  // ---- the view

  /** @param {vscode.WebviewView} view */
  resolveWebviewView(view) {
    const media = vscode.Uri.joinPath(this.context.extensionUri, "media");
    view.webview.options = { enableScripts: true, localResourceRoots: [media] };
    const n = nonce();
    const css = view.webview.asWebviewUri(vscode.Uri.joinPath(media, "agent.css"));
    const js = view.webview.asWebviewUri(vscode.Uri.joinPath(media, "agent.js"));
    const logo = view.webview.asWebviewUri(vscode.Uri.joinPath(media, "palm.svg"));
    view.webview.html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src ${view.webview.cspSource} data:; style-src ${view.webview.cspSource} 'unsafe-inline'; script-src 'nonce-${n}';">
<meta name="viewport" content="width=device-width, initial-scale=1">
<link rel="stylesheet" href="${css}">
</head>
<body data-logo="${logo}">
<div id="app"></div>
<script nonce="${n}" src="${js}"></script>
</body>
</html>`;
    view.webview.onDidReceiveMessage((m) => this.onMessage(m));
    view.onDidChangeVisibility(() => vscode.commands.executeCommand("setContext", "palm.agentFocused", view.visible));
    view.onDidDispose(() => this.views.delete(view));
    this.views.add(view);
    view.title = this.title();
  }

  /** The tab's name, as Cursor names its agents: the first ask, or "New Agent". */
  title() {
    const first = this.messages.find((m) => m.user);
    if (!first) return "New Agent";
    const line = first.text.split("\n")[0].trim();
    return line.length > 28 ? line.slice(0, 27).trimEnd() + "…" : line;
  }

  post(message) {
    const title = message.type === "state" ? this.title() : null;
    for (const view of this.views) {
      if (title && view.title !== title) view.title = title;
      view.webview.postMessage(message);
    }
  }

  state() {
    return {
      type: "state",
      messages: this.messages,
      model: this.model,
      models: this.models,
      mode: this.mode,
      busy: !!this.proc,
      attach: this.attach,
      context: editorContext(),
      project: path.basename(workspaceRoot()),
      trusted: vscode.workspace.isTrusted,
    };
  }

  sendContext() {
    this.post({ type: "context", context: editorContext() });
  }

  save() {
    const messages = this.messages.slice(-60);
    this.context.workspaceState.update("palm.chat", { messages, session: this.session });
  }

  onMessage(m) {
    switch (m.type) {
      case "ready":
        this.post(this.state());
        break;
      case "send":
        this.send(String(m.text || ""));
        break;
      case "stop":
        this.stop();
        break;
      case "newChat":
        this.newChat();
        break;
      case "model":
        this.model = String(m.model || "");
        this.context.globalState.update("palm.model", this.model);
        this.post(this.state());
        break;
      case "mode":
        this.mode = m.mode === "ask" ? "ask" : "agent";
        this.context.globalState.update("palm.mode", this.mode);
        this.post(this.state());
        break;
      case "attach":
        this.attach = !!m.attach;
        this.post(this.state());
        break;
      case "open":
        this.openFile(String(m.path || ""), m.line);
        break;
      case "link":
        if (/^https?:\/\//.test(String(m.url))) vscode.env.openExternal(vscode.Uri.parse(String(m.url)));
        break;
      case "copy":
        vscode.env.clipboard.writeText(String(m.text || ""));
        break;
      case "react":
        this.react(m.index, m.reaction);
        break;
      case "trust":
        vscode.commands.executeCommand("workbench.trust.manage");
        break;
    }
  }

  async openFile(rel, line) {
    if (!rel) return;
    const root = workspaceRoot();
    const file = path.isAbsolute(rel) ? rel : path.join(root, rel);
    if (!fs.existsSync(file)) return;
    const doc = await vscode.workspace.openTextDocument(vscode.Uri.file(file));
    const editor = await vscode.window.showTextDocument(doc, { preview: true, viewColumn: vscode.ViewColumn.One });
    if (line && Number(line) > 0) {
      const pos = new vscode.Position(Number(line) - 1, 0);
      editor.selection = new vscode.Selection(pos, pos);
      editor.revealRange(new vscode.Range(pos, pos), vscode.TextEditorRevealType.InCenterIfOutsideViewport);
    }
  }

  react(index, reaction) {
    const m = this.messages[index];
    if (!m || m.user) return;
    m.reaction = m.reaction === reaction ? null : reaction;
    this.save();
    this.post(this.state());
  }

  newChat() {
    this.stop();
    this.messages = [];
    this.session = null;
    this.save();
    this.post(this.state());
    this.post({ type: "focus" });
  }

  loadModels() {
    const bin = findOpencode();
    if (!bin) return;
    cp.execFile(bin, ["models"], { env: { ...process.env, PATH: searchPath(), NO_COLOR: "1" }, timeout: 20000 }, (err, stdout) => {
      if (err) return;
      const models = String(stdout)
        .split("\n")
        .map((l) => l.trim())
        .filter((l) => /^[\w.-]+\/[\w.:@/-]+$/.test(l));
      if (models.length) {
        this.models = models;
        if (!this.model) this.model = models.includes("opencode/big-pickle") ? "opencode/big-pickle" : models[0];
        this.post(this.state());
      }
    });
  }

  // ---- a turn

  stop() {
    if (this.proc) {
      try {
        this.proc.kill("SIGTERM");
      } catch {
        // already gone
      }
    }
  }

  send(text) {
    text = text.trim();
    if (!text || this.proc) return;
    if (!vscode.workspace.isTrusted) {
      vscode.commands.executeCommand("workbench.trust.manage");
      return;
    }
    const bin = findOpencode();
    if (!bin) {
      vscode.window.showErrorMessage("Palm needs OpenCode to run the agent. Install it from Palm (Settings → Accounts) or with `brew install opencode`.");
      return;
    }
    const ctx = this.attach ? editorContext() : null;
    let prompt = text;
    if (ctx) {
      prompt += `\n\n<editor>\nOpen file: ${ctx.file}`;
      if (ctx.selection) prompt += `\nSelected lines ${ctx.selection.start}-${ctx.selection.end}:\n\`\`\`\n${ctx.selection.text}\n\`\`\``;
      prompt += "\n</editor>";
    }
    this.messages.push({ user: true, text, context: ctx ? ctx.label : null, at: Date.now() });
    const reply = { user: false, text: "", reasoning: "", tools: [], changed: [], at: Date.now(), busy: true, error: null, finished: null };
    this.messages.push(reply);
    this.post(this.state());

    const args = ["run", "--format", "json", "--thinking"];
    if (this.model) args.push("-m", this.model);
    if (this.session) args.push("-s", this.session);
    if (this.mode === "ask") args.push("--agent", "plan");
    else args.push("--auto");
    args.push(prompt);

    const root = workspaceRoot();
    const env = { ...process.env, PWD: root, PATH: searchPath(), NO_COLOR: "1" };
    delete env.OLDPWD;
    const proc = cp.spawn(bin, args, { cwd: root, env, stdio: ["ignore", "pipe", "pipe"] });
    this.proc = proc;
    let buffer = "";
    let stderr = "";
    let failure = null;

    const handle = (line) => {
      let event;
      try {
        event = JSON.parse(line);
      } catch {
        return;
      }
      if (event.sessionID) this.session = event.sessionID;
      const part = event.part || {};
      switch (event.type) {
        case "text":
          if (part.text) reply.text += (reply.text ? "\n\n" : "") + part.text;
          break;
        case "reasoning":
          if (part.text) reply.reasoning += (reply.reasoning ? "\n\n" : "") + part.text;
          break;
        case "tool_use": {
          const name = part.tool || "tool";
          const state = part.state || {};
          const input = state.input || {};
          const output = state.output !== undefined ? state.output : state.error;
          const tool = {
            name,
            summary: summarise(name, input),
            status: state.status || "running",
            output: typeof output === "string" ? output.slice(0, 20000) : output ? JSON.stringify(output).slice(0, 20000) : "",
            file: input.filePath || input.file_path || input.path || null,
          };
          if (tool.file) tool.file = vscode.workspace.asRelativePath(tool.file, false);
          reply.tools.push(tool);
          if (EDIT_TOOLS.has(name) && tool.file && tool.status === "completed" && !reply.changed.includes(tool.file)) {
            reply.changed.push(tool.file);
          }
          break;
        }
        case "error": {
          const e = event.error || {};
          failure = (e.data && e.data.message) || e.message || JSON.stringify(e);
          break;
        }
      }
      this.flush(reply);
    };

    proc.stdout.on("data", (chunk) => {
      buffer += chunk.toString("utf8");
      let i;
      while ((i = buffer.indexOf("\n")) >= 0) {
        const line = buffer.slice(0, i).trim();
        buffer = buffer.slice(i + 1);
        if (line) handle(line);
      }
    });
    proc.stderr.on("data", (chunk) => {
      stderr = (stderr + chunk.toString("utf8")).slice(-4000);
    });
    proc.on("error", (err) => {
      failure = err.message;
    });
    proc.on("close", (code, signal) => {
      if (buffer.trim()) handle(buffer.trim());
      this.proc = null;
      reply.busy = false;
      reply.finished = Date.now();
      if (signal && !reply.text) reply.text = "Stopped.";
      else if (failure || (code && !reply.text)) reply.error = failure || stderr.trim().split("\n").slice(-3).join("\n") || `OpenCode exited with code ${code}.`;
      this.save();
      this.post(this.state());
    });
  }

  /** Send the reply as it grows, at most every 50 ms. */
  flush(reply) {
    if (this.flushTimer) return;
    this.flushTimer = setTimeout(() => {
      this.flushTimer = null;
      this.post({ type: "reply", index: this.messages.indexOf(reply), message: reply });
    }, 50);
  }
}

module.exports = { activate, deactivate };
