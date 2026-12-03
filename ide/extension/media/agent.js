// The agent panel. Plain DOM, no framework: the extension sends the whole
// chat as state, and the reply in flight as it grows.
(function () {
  "use strict";
  const vscode = acquireVsCodeApi();
  const app = document.getElementById("app");
  const logo = document.body.dataset.logo;
  const REACTIONS = [
    ["🤩", "Loved it"],
    ["👍", "Good response"],
    ["🥲", "Almost there"],
    ["👎", "Bad response"],
    ["😣", "Frustrating"],
  ];
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  let state = { messages: [], models: [], model: "", mode: "agent", busy: false, attach: true, context: null, project: "" };
  const open = new Set(); // unfolded thinking / tool rows, by key
  let draft = (vscode.getState() || {}).draft || "";

  // ---- helpers

  function el(tag, attrs, ...children) {
    const node = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs || {})) {
      if (v === undefined || v === null || v === false) continue;
      if (k === "class") node.className = v;
      else if (k.startsWith("on")) node.addEventListener(k.slice(2), v);
      else if (k === "html") node.innerHTML = v;
      else node.setAttribute(k, v === true ? "" : v);
    }
    for (const child of children.flat()) {
      if (child === null || child === undefined || child === false) continue;
      node.append(child instanceof Node ? child : document.createTextNode(String(child)));
    }
    return node;
  }

  function esc(s) {
    return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
  }

  const ICONS = {
    sparkle: '<path d="M12 3l1.9 5.6L19.5 10l-5.6 1.9L12 17.5l-1.9-5.6L4.5 10l5.6-1.4z"/>',
    check: '<path d="M20 6 9 17l-5-5"/>',
    x: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
    chevron: '<path d="m9 18 6-6-6-6"/>',
    file: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/>',
    search: '<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/>',
    terminal: '<path d="m4 17 6-6-6-6"/><path d="M12 19h8"/>',
    pencil: '<path d="M21.2 6.8a2.8 2.8 0 0 0-4-4L3.8 16.2a2 2 0 0 0-.5.8l-1.3 4.4a.5.5 0 0 0 .6.6l4.4-1.3a2 2 0 0 0 .8-.5z"/>',
    globe: '<circle cx="12" cy="12" r="10"/><path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20"/><path d="M2 12h20"/>',
    tool: '<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.8-3.8a6 6 0 0 1-7.9 7.9l-6.9 6.9a2.1 2.1 0 0 1-3-3l6.9-6.9a6 6 0 0 1 7.9-7.9z"/>',
    copy: '<rect width="14" height="14" x="8" y="8" rx="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>',
    up: '<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>',
    stop: '<rect width="12" height="12" x="6" y="6" rx="2" fill="currentColor"/>',
    at: '<circle cx="12" cy="12" r="4"/><path d="M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8"/>',
    smile: '<path d="M21 12a9 9 0 1 1-9-9"/><circle cx="8.9" cy="10" r="1.35" fill="currentColor" stroke="none"/><circle cx="15.1" cy="10" r="1.35" fill="currentColor" stroke="none"/><path d="M8 13.9a4.7 4.7 0 0 0 8 0"/><path d="M19 2.5v5M21.5 5h-5"/>',
  };
  function icon(name, cls) {
    const span = el("span", { class: "icon " + (cls || ""), "aria-hidden": "true" });
    span.innerHTML = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">${ICONS[name] || ICONS.tool}</svg>`;
    return span;
  }

  function elapsed(ms) {
    const s = Math.max(0, Math.round(ms / 1000));
    return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, "0")}s`;
  }

  function toolIcon(name) {
    name = String(name).toLowerCase();
    if (/(read|view|list|ls|glob)/.test(name)) return "file";
    if (/(grep|search|find)/.test(name) && !/web/.test(name)) return "search";
    if (/(bash|shell|command|exec|run)/.test(name)) return "terminal";
    if (/(edit|write|patch|create|replace)/.test(name)) return "pencil";
    if (/(web|fetch|http)/.test(name)) return "globe";
    return "tool";
  }

  function toolVerb(name) {
    name = String(name).toLowerCase();
    if (/(read|view)/.test(name)) return "Read";
    if (/(list|ls|glob)/.test(name)) return "Listed";
    if (/(grep|search|find)/.test(name) && !/web/.test(name)) return "Searched";
    if (/(bash|shell|command|exec|run)/.test(name)) return "Ran";
    if (/(edit|patch|replace)/.test(name)) return "Edited";
    if (/(write|create)/.test(name)) return "Wrote";
    if (/websearch|web_search/.test(name)) return "Searched the web";
    if (/(fetch|http)/.test(name)) return "Read";
    if (/todo/.test(name)) return "Planned";
    return name.charAt(0).toUpperCase() + name.slice(1);
  }

  // ---- markdown, small and safe: everything is escaped first

  function inline(text) {
    let s = esc(text);
    s = s.replace(/`([^`]+)`/g, (_, code) => {
      const ref = code.match(/^([\w./-]+\.\w+)(?::(\d+))?$/);
      return ref ? `<code class="ref" data-path="${ref[1]}" data-line="${ref[2] || ""}">${code}</code>` : `<code>${code}</code>`;
    });
    s = s.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
    s = s.replace(/(^|[^*])\*([^*\n]+)\*/g, "$1<em>$2</em>");
    s = s.replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="#" data-url="$2">$1</a>');
    s = s.replace(/(^|[\s(])(https?:\/\/[^\s<)]+)/g, '$1<a href="#" data-url="$2">$2</a>');
    return s;
  }

  function markdown(src) {
    const out = [];
    const lines = String(src).replace(/\r/g, "").split("\n");
    let i = 0;
    let para = [];
    const flush = () => {
      if (para.length) out.push(`<p>${inline(para.join(" "))}</p>`);
      para = [];
    };
    while (i < lines.length) {
      const line = lines[i];
      const fence = line.match(/^\s*```(\S*)/);
      if (fence) {
        flush();
        const body = [];
        i++;
        while (i < lines.length && !/^\s*```/.test(lines[i])) body.push(lines[i++]);
        i++;
        out.push(`<div class="code"><div class="code-bar"><span>${esc(fence[1] || "code")}</span><button class="copy-code" title="Copy">Copy</button></div><pre><code>${esc(body.join("\n"))}</code></pre></div>`);
        continue;
      }
      const h = line.match(/^(#{1,4})\s+(.*)$/);
      if (h) {
        flush();
        out.push(`<h${h[1].length + 2}>${inline(h[2])}</h${h[1].length + 2}>`);
        i++;
        continue;
      }
      if (/^\s*([-*+]|\d+[.)])\s+/.test(line)) {
        flush();
        const ordered = /^\s*\d/.test(line);
        const items = [];
        while (i < lines.length && /^\s*([-*+]|\d+[.)])\s+/.test(lines[i])) {
          items.push(`<li>${inline(lines[i].replace(/^\s*([-*+]|\d+[.)])\s+/, ""))}</li>`);
          i++;
        }
        out.push(ordered ? `<ol>${items.join("")}</ol>` : `<ul>${items.join("")}</ul>`);
        continue;
      }
      if (/^\s*>\s?/.test(line)) {
        flush();
        out.push(`<blockquote>${inline(line.replace(/^\s*>\s?/, ""))}</blockquote>`);
        i++;
        continue;
      }
      if (!line.trim()) {
        flush();
        i++;
        continue;
      }
      para.push(line.trim());
      i++;
    }
    flush();
    return out.join("");
  }

  // ---- reactions (the EmojiReaction pill, in DOM)

  function burst(fromEl, emoji, layer) {
    if (reduced) return;
    const from = fromEl.getBoundingClientRect();
    const base = layer.getBoundingClientRect();
    for (let i = 0; i < 5; i++) {
      const lane = Math.random() * 2 - 1;
      const dir = lane < 0 ? -1 : 1;
      const tilt = (1 + Math.random() * 3) * dir;
      const travel = 450 * (0.86 + Math.random() * 0.14);
      const scale = 0.78 + Math.random() * 0.27;
      const blur = 26 * (0.18 + Math.random() * 0.12);
      const fadeAt = 0.55 + Math.random() * 0.33;
      const duration = 1400 + Math.random() * 400;
      const p = el("span", { class: "particle" }, emoji);
      p.style.left = `${from.left + from.width / 2 - base.left - 13}px`;
      p.style.top = `${from.top + from.height / 2 - base.top - 13}px`;
      layer.append(p);
      const x0 = lane * 6;
      const x1 = x0 + lane * 78;
      const ease = (t) => {
        // cubic-bezier(0.4, 0.3, 0.5, 1) for y and x, sampled for keyframes
        let lo = 0, hi = 1, u = t;
        for (let k = 0; k < 20; k++) {
          u = (lo + hi) / 2;
          const x = 3 * (1 - u) * (1 - u) * u * 0.4 + 3 * (1 - u) * u * u * 0.5 + u * u * u;
          if (x < t) lo = u; else hi = u;
        }
        return 3 * (1 - u) * (1 - u) * u * 0.3 + 3 * (1 - u) * u * u * 1 + u * u * u;
      };
      const frames = [];
      for (let k = 0; k <= 24; k++) {
        const t = k / 24;
        const c = ease(t);
        const sc = t < 0.1 ? 0.6 + (scale * 1.15 - 0.6) * (t / 0.1) : t < 0.22 ? scale * 1.15 + (scale - scale * 1.15) * ((t - 0.1) / 0.12) : scale + (scale * 0.75 - scale) * ((t - 0.22) / 0.78);
        const rot = t < 0.3 ? tilt * (t / 0.3) : t < 0.65 ? tilt + (-0.65 * tilt - tilt) * ((t - 0.3) / 0.35) : -0.65 * tilt + (0.35 * tilt + 0.65 * tilt) * ((t - 0.65) / 0.35);
        const op = t < 0.03 ? t / 0.03 : t < fadeAt ? 1 : 1 - (t - fadeAt) / (1 - fadeAt);
        const bl = t < 0.12 ? 0 : blur * ((c - ease(0.12)) / (1 - ease(0.12)));
        frames.push({ offset: t, transform: `translate(${x0 + (x1 - x0) * c}px, ${-travel * c}px) scale(${sc}) rotate(${rot}deg)`, opacity: op, filter: `blur(${bl.toFixed(2)}px)` });
      }
      const anim = p.animate(frames, { duration, delay: i * 250, easing: "linear", fill: "both" });
      anim.onfinish = () => p.remove();
    }
  }

  function reactions(index, current) {
    const wrap = el("div", { class: "react" });
    const trigger = el("button", { class: "react-trigger", title: current !== null && current !== undefined ? `Reacted: ${REACTIONS[current][1].toLowerCase()}` : "Add a reaction" });
    if (current !== null && current !== undefined) trigger.append(el("span", { class: "emoji small" }, REACTIONS[current][0]));
    else trigger.append(icon("smile"));
    wrap.append(trigger);
    let pill = null;
    let hold = null;
    const close = () => {
      if (!pill) return;
      const p = pill;
      pill = null;
      clearInterval(hold);
      p.classList.add("closing");
      setTimeout(() => p.remove(), 180);
      trigger.replaceChildren(current !== null && current !== undefined ? el("span", { class: "emoji small" }, REACTIONS[current][0]) : icon("smile"));
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("keydown", keys, true);
    };
    const outside = (e) => {
      if (!wrap.contains(e.target)) close();
    };
    let active = 0;
    const keys = (e) => {
      if (!pill) return;
      const buttons = [...pill.querySelectorAll(".react-item")];
      if (e.key === "Escape") { close(); trigger.focus(); e.preventDefault(); }
      else if (e.key === "ArrowRight") { active = (active + 1) % buttons.length; buttons[active].focus(); e.preventDefault(); }
      else if (e.key === "ArrowLeft") { active = (active + buttons.length - 1) % buttons.length; buttons[active].focus(); e.preventDefault(); }
    };
    const pick = (i, from) => {
      current = i;
      burst(from, REACTIONS[i][0], pill);
      vscode.postMessage({ type: "react", index, reaction: i });
    };
    trigger.addEventListener("click", () => {
      if (pill) return close();
      pill = el("div", { class: "react-pill", role: "menu", "aria-label": "Pick a reaction" });
      REACTIONS.forEach(([glyph, label], i) => {
        const b = el("button", { class: "react-item", role: "menuitem", title: label, "aria-label": label }, el("span", { class: "emoji" }, glyph));
        b.style.animationDelay = `${40 + i * 35}ms`;
        b.addEventListener("pointerdown", () => {
          pick(i, b);
          clearInterval(hold);
          hold = setInterval(() => pick(i, b), 550);
        });
        for (const ev of ["pointerup", "pointerleave", "pointercancel"]) b.addEventListener(ev, () => clearInterval(hold));
        b.addEventListener("click", (e) => { if (e.detail === 0) pick(i, b); });
        pill.append(b);
      });
      pill.append(el("span", { class: "tail big" }), el("span", { class: "tail small" }));
      wrap.append(pill);
      trigger.replaceChildren(icon("x"));
      pill.querySelector(".react-item").focus({ preventScroll: true });
      document.addEventListener("pointerdown", outside, true);
      document.addEventListener("keydown", keys, true);
    });
    return wrap;
  }

  // ---- views

  function statusLine(m, key) {
    const busy = m.busy;
    const thinking = (m.reasoning || "").trim().length > 0;
    let label;
    let kind;
    if (busy) {
      const last = m.tools[m.tools.length - 1];
      label = m.text ? "Writing" : last && !m.text ? `${toolVerb(last.name)}${last.summary ? " " + last.summary : ""}` : "Thinking";
      kind = "busy";
    } else if (m.error) {
      label = `Failed after ${elapsed((m.finished || Date.now()) - m.at)}`;
      kind = "error";
    } else {
      label = `Worked for ${elapsed((m.finished || Date.now()) - m.at)}`;
      kind = "done";
    }
    const row = el("button", { class: `status ${kind} ${thinking ? "foldable" : ""}`, disabled: !thinking }, icon(kind === "done" ? "check" : kind === "error" ? "x" : "sparkle", "status-icon"), el("span", { class: busy ? "label shimmer" : "label" }, label));
    if (busy) row.append(el("span", { class: "timer", "data-since": m.at }, elapsed(Date.now() - m.at)));
    if (thinking) row.append(icon("chevron", open.has(key) ? "chev open" : "chev"));
    row.addEventListener("click", () => {
      open.has(key) ? open.delete(key) : open.add(key);
      render();
    });
    const out = [row];
    if (thinking && open.has(key)) out.push(el("div", { class: "thinking", html: markdown(m.reasoning) }));
    return out;
  }

  function tools(m, key) {
    if (!m.tools.length) return null;
    const list = el("div", { class: "tools" });
    m.tools.forEach((t, j) => {
      const k = `${key}-tool-${j}`;
      const failed = t.status === "error";
      const row = el("button", { class: `tool ${failed ? "failed" : ""}` }, icon(toolIcon(t.name)), el("span", { class: "verb" }, toolVerb(t.name)), el("span", { class: "summary" }, t.summary || ""));
      row.addEventListener("click", () => {
        if (t.file && /(edit|write|patch|create|replace)/i.test(t.name)) {
          vscode.postMessage({ type: "open", path: t.file });
          return;
        }
        open.has(k) ? open.delete(k) : open.add(k);
        render();
      });
      list.append(row);
      if (open.has(k) && t.output) list.append(el("pre", { class: "tool-output" }, String(t.output).slice(0, 6000)));
    });
    return list;
  }

  function message(m, i) {
    const key = `m${i}`;
    if (m.user) {
      return el("div", { class: "msg user" }, m.context ? el("div", { class: "ctx-chip" }, icon("at"), m.context) : null, el("div", { class: "bubble" }, m.text));
    }
    const body = el("div", { class: "msg agent" });
    body.append(...statusLine(m, key));
    const t = tools(m, key);
    if (t) body.append(t);
    if (m.text) body.append(el("div", { class: "md", html: markdown(m.text) }));
    if (m.error) body.append(el("div", { class: "error" }, m.error));
    if (m.changed && m.changed.length && !m.busy) {
      const files = el("div", { class: "changed" }, el("div", { class: "changed-title" }, `Edited ${m.changed.length} file${m.changed.length === 1 ? "" : "s"}`));
      for (const f of m.changed) {
        const b = el("button", { class: "changed-file" }, icon("file"), f);
        b.addEventListener("click", () => vscode.postMessage({ type: "open", path: f }));
        files.append(b);
      }
      body.append(files);
    }
    if (!m.busy && (m.text || m.error)) {
      const copy = el("button", { class: "action", title: "Copy" }, icon("copy"));
      copy.addEventListener("click", () => {
        vscode.postMessage({ type: "copy", text: m.text });
        copy.replaceChildren(icon("check"));
        setTimeout(() => copy.replaceChildren(icon("copy")), 1600);
      });
      body.append(el("div", { class: "actions" }, copy, reactions(i, m.reaction === undefined ? null : m.reaction)));
    }
    return body;
  }

  function empty() {
    const suggestions = ["Explain this project", "Find and fix a bug", "Write tests for the open file"];
    return el(
      "div",
      { class: "empty" },
      el("img", { class: "logo", src: logo, alt: "" }),
      el("div", { class: "empty-title" }, "Palm"),
      el("div", { class: "empty-sub" }, `Plan, build and fix in ${state.project || "this folder"}.`),
      el(
        "div",
        { class: "suggestions" },
        suggestions.map((s) => {
          const b = el("button", { class: "suggestion" }, s);
          b.addEventListener("click", () => send(s));
          return b;
        })
      )
    );
  }

  function trustCard() {
    const b = el("button", { class: "trust-button" }, "Trust this folder");
    b.addEventListener("click", () => vscode.postMessage({ type: "trust" }));
    return el(
      "div",
      { class: "trust" },
      el("div", { class: "trust-title" }, "Restricted mode"),
      el("div", { class: "trust-sub" }, "The agent edits files and runs commands, so it waits until you trust this folder."),
      b
    );
  }

  function composer() {
    const box = el("div", { class: "composer" });
    if (state.context && state.attach) {
      const chip = el("button", { class: "ctx-chip live", title: "The agent sees this file. Click to leave it out." }, icon("file"), state.context.label, icon("x", "chip-x"));
      chip.addEventListener("click", () => vscode.postMessage({ type: "attach", attach: false }));
      box.append(chip);
    } else if (state.context) {
      const chip = el("button", { class: "ctx-chip off", title: "Let the agent see the open file" }, icon("at"), "Add open file");
      chip.addEventListener("click", () => vscode.postMessage({ type: "attach", attach: true }));
      box.append(chip);
    }
    const input = el("textarea", { class: "input", rows: "1", placeholder: state.busy ? "Palm is working…" : "Plan, build, fix — @ a file for context" });
    input.value = draft;
    const grow = () => {
      input.style.height = "auto";
      input.style.height = Math.min(input.scrollHeight, 220) + "px";
    };
    input.addEventListener("input", () => {
      draft = input.value;
      vscode.setState({ draft });
      grow();
    });
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        send(input.value);
      }
    });
    setTimeout(grow, 0);
    const mode = el("select", { class: "select", title: "Agent edits files and runs commands; Ask only reads and plans." }, el("option", { value: "agent", selected: state.mode === "agent" }, "Agent"), el("option", { value: "ask", selected: state.mode === "ask" }, "Ask"));
    mode.addEventListener("change", () => vscode.postMessage({ type: "mode", mode: mode.value }));
    const models = state.models.length ? state.models : state.model ? [state.model] : [];
    const model = el("select", { class: "select model", title: "Model" }, models.length ? models.map((id) => el("option", { value: id, selected: id === state.model }, id.replace(/^opencode\//, ""))) : el("option", { value: "" }, "Default model"));
    model.addEventListener("change", () => vscode.postMessage({ type: "model", model: model.value }));
    const go = state.busy ? el("button", { class: "send stop", title: "Stop" }, icon("stop")) : el("button", { class: "send", title: "Send (Enter)" }, icon("up"));
    go.addEventListener("click", () => (state.busy ? vscode.postMessage({ type: "stop" }) : send(input.value)));
    box.append(input, el("div", { class: "composer-bar" }, mode, model, el("span", { class: "spacer" }), go));
    return box;
  }

  function send(text) {
    text = String(text || "").trim();
    if (!text || state.busy) return;
    draft = "";
    vscode.setState({ draft });
    vscode.postMessage({ type: "send", text });
  }

  let scroller = null;
  function render() {
    const atBottom = !scroller || scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 40;
    const keepTop = scroller ? scroller.scrollTop : 0;
    const focused = document.activeElement && document.activeElement.classList.contains("input");
    const list = el("div", { class: "messages" });
    if (state.trusted === false) list.append(trustCard());
    if (!state.messages.length) list.append(empty());
    state.messages.forEach((m, i) => list.append(message(m, i)));
    const comp = composer();
    // Like Cursor: a new agent opens with the composer at the top.
    const fresh = !state.messages.length;
    comp.classList.toggle("top", fresh);
    list.classList.toggle("fresh", fresh);
    if (fresh) app.replaceChildren(comp, list);
    else app.replaceChildren(list, comp);
    scroller = list;
    list.scrollTop = atBottom ? list.scrollHeight : keepTop;
    if (focused) {
      const input = comp.querySelector(".input");
      input.focus();
      input.setSelectionRange(input.value.length, input.value.length);
    }
  }

  // Links, file references and code copy buttons.
  app.addEventListener("click", (e) => {
    const a = e.target.closest("a[data-url]");
    if (a) {
      e.preventDefault();
      vscode.postMessage({ type: "link", url: a.dataset.url });
      return;
    }
    const ref = e.target.closest("code.ref");
    if (ref) {
      vscode.postMessage({ type: "open", path: ref.dataset.path, line: ref.dataset.line ? Number(ref.dataset.line) : undefined });
      return;
    }
    const copy = e.target.closest(".copy-code");
    if (copy) {
      vscode.postMessage({ type: "copy", text: copy.closest(".code").querySelector("code").textContent });
      copy.textContent = "Copied";
      setTimeout(() => (copy.textContent = "Copy"), 1600);
    }
  });

  // The running timer.
  setInterval(() => {
    for (const t of document.querySelectorAll(".timer[data-since]")) t.textContent = elapsed(Date.now() - Number(t.dataset.since));
  }, 500);

  window.addEventListener("message", (event) => {
    const m = event.data;
    switch (m.type) {
      case "state":
        state = m;
        render();
        break;
      case "reply":
        if (m.index >= 0) {
          state.messages[m.index] = m.message;
          render();
        }
        break;
      case "context": {
        // Only the composer shows the context; leave the chat as it is.
        state.context = m.context;
        const old = app.querySelector(".composer");
        if (!old) break;
        const focused = document.activeElement && document.activeElement.classList.contains("input");
        const next = composer();
        old.replaceWith(next);
        if (focused) {
          const input = next.querySelector(".input");
          input.focus();
          input.setSelectionRange(input.value.length, input.value.length);
        }
        break;
      }
      case "insert": {
        draft = (draft ? draft.replace(/\s*$/, " ") : "") + m.text;
        vscode.setState({ draft });
        render();
        break;
      }
      case "focus": {
        const input = document.querySelector(".input");
        if (input) {
          input.focus();
          input.setSelectionRange(input.value.length, input.value.length);
        }
        break;
      }
    }
  });

  render();
  vscode.postMessage({ type: "ready" });
})();
