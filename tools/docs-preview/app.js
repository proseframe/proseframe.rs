// Docs preview client. Reads pages from serve.py, renders them with the
// vendored marked, and saves edits as suggestions (never to the source).
"use strict";

const $ = (id) => document.getElementById(id);

const state = {
  config: null, // { docsRoot, home } repo-relative
  tree: [],
  path: null, // current page, docs-relative ("README.md" is the home page)
  page: null, // { source, suggestion, title }
  view: "suggestion", // "suggestion" | "original" | "diff" while reading
  editing: false,
  editBase: "", // textarea content when editing started
  collapsed: new Set(),
};

// Markdown ---------------------------------------------------------------

function slugify(text) {
  return text
    .toLowerCase()
    .replace(/<[^>]*>/g, "")
    .replace(/&[a-z#0-9]+;/g, "")
    .replace(/[^\p{L}\p{N}\s_-]/gu, "")
    .trim()
    .replace(/\s/g, "-");
}

function render(markdown, container) {
  const seen = new Map();
  const renderer = {
    heading({ tokens, depth }) {
      const inner = this.parser.parseInline(tokens);
      let id = slugify(inner);
      const n = seen.get(id) || 0;
      seen.set(id, n + 1);
      if (n) id += "-" + n;
      return `<h${depth} id="${id}">${inner}</h${depth}>\n`;
    },
  };
  const parser = new marked.Marked({ gfm: true, renderer });
  container.innerHTML = parser.parse(markdown);
  renderAlerts(container);
  wireLinks(container);
}

// GitHub-style alerts: a blockquote whose first line is `[!TIP]`, `[!NOTE]`,
// `[!IMPORTANT]`, `[!WARNING]` or `[!CAUTION]` renders as a callout, as it
// does on GitHub.
function renderAlerts(container) {
  for (const quote of container.querySelectorAll("blockquote")) {
    const first = quote.querySelector("p");
    if (!first) continue;
    const match = first.innerHTML.match(/^\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\]\s*(<br>)?\s*/);
    if (!match) continue;
    const kind = match[1].toLowerCase();
    first.innerHTML = first.innerHTML.slice(match[0].length);
    if (!first.innerHTML.trim()) first.remove();
    const title = document.createElement("p");
    title.className = "alert-title";
    title.textContent = kind[0].toUpperCase() + kind.slice(1);
    quote.prepend(title);
    quote.classList.add("alert", "alert-" + kind);
  }
}

// Links ------------------------------------------------------------------

function repoPathOf(path) {
  return path === "README.md" ? state.config.home : state.config.docsRoot + "/" + path;
}

function normalize(parts) {
  const out = [];
  for (const part of parts) {
    if (part === "" || part === ".") continue;
    if (part === "..") {
      if (!out.length) return null;
      out.pop();
    } else out.push(part);
  }
  return out.join("/");
}

// Resolve a relative link on the current page to a docs page, or null.
function resolveLink(href) {
  const [target, anchor] = href.split("#");
  if (!target) return { path: state.path, anchor };
  const base = repoPathOf(state.path).split("/").slice(0, -1);
  let repo = normalize(base.concat(decodeURIComponent(target).split("/")));
  if (repo === null) return null;
  const root = state.config.docsRoot;
  if (repo === state.config.home) return { path: "README.md", anchor };
  if (repo === root) repo = root + "/README.md";
  if (!repo.startsWith(root + "/")) return null;
  let rel = repo.slice(root.length + 1);
  if (!rel.endsWith(".md") && findNode(rel + "/README.md")) rel += "/README.md";
  if (rel === "README.md" || !findNode(rel)) return null;
  return { path: rel, anchor };
}

function wireLinks(container) {
  for (const a of container.querySelectorAll("a[href]")) {
    const href = a.getAttribute("href");
    if (/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith("//")) {
      a.target = "_blank";
      a.rel = "noopener noreferrer";
      continue;
    }
    const to = resolveLink(href);
    if (!to) {
      a.classList.add("dead");
      a.title = "Not a page in these docs: " + href;
      a.addEventListener("click", (e) => e.preventDefault());
      continue;
    }
    a.href = hashFor(to.path, to.anchor);
  }
}

// Navigation -------------------------------------------------------------

function hashFor(path, anchor) {
  return "#" + path + (anchor ? "#" + anchor : "");
}

function parseHash() {
  const raw = decodeURIComponent(location.hash.slice(1));
  const i = raw.indexOf("#");
  const path = i < 0 ? raw : raw.slice(0, i);
  const anchor = i < 0 ? "" : raw.slice(i + 1);
  return { path: path || "README.md", anchor };
}

function* walk(nodes, parents = []) {
  for (const node of nodes) {
    yield [node, parents];
    yield* walk(node.children, parents.concat([node]));
  }
}

function findNode(path) {
  for (const [node] of walk(state.tree)) if (node.path === path) return node;
  return null;
}

function renderNav() {
  const ul = $("nav");
  ul.innerHTML = "";
  const build = (nodes, into) => {
    nodes.forEach((node, i) => {
      const key = node.path || "section:" + node.title + ":" + i;
      const li = document.createElement("li");
      const row = document.createElement("div");
      row.className = "row";
      const twisty = document.createElement("button");
      twisty.className = "twisty";
      twisty.type = "button";
      if (node.children.length) {
        const collapsed = state.collapsed.has(key);
        li.classList.toggle("collapsed", collapsed);
        twisty.textContent = collapsed ? "▸" : "▾";
        twisty.setAttribute("aria-label", collapsed ? "Expand" : "Collapse");
        twisty.onclick = () => {
          state.collapsed.has(key) ? state.collapsed.delete(key) : state.collapsed.add(key);
          renderNav();
        };
      } else {
        twisty.classList.add("blank");
        twisty.tabIndex = -1;
      }
      row.appendChild(twisty);
      let label;
      if (node.path) {
        label = document.createElement("a");
        label.href = hashFor(node.path);
        if (node.path === state.path) label.classList.add("current");
      } else {
        label = document.createElement("span");
        label.className = "label";
        label.onclick = twisty.onclick;
      }
      label.textContent = node.title;
      if (node.core) {
        const star = document.createElement("span");
        star.className = "core";
        star.textContent = "\u2605";
        star.title = "Core page: most readers reach it, or it most needs a human eye";
        label.appendChild(star);
      }
      if (node.hasSuggestion) {
        const dot = document.createElement("span");
        dot.className = "dot";
        dot.title = "Has suggested changes";
        label.appendChild(dot);
      }
      row.appendChild(label);
      li.appendChild(row);
      if (node.children.length) {
        const sub = document.createElement("ul");
        build(node.children, sub);
        li.appendChild(sub);
      }
      into.appendChild(li);
    });
  };
  build(state.tree, ul);
}

async function loadTree() {
  state.tree = await (await fetch("/api/tree")).json();
  renderNav();
}

async function loadPage(path, anchor) {
  const res = await fetch("/api/page?path=" + encodeURIComponent(path));
  if (!res.ok) {
    state.path = path;
    state.page = null;
    $("page-path").textContent = path;
    $("reader").innerHTML = `<p>Couldn’t open <code>${path}</code>: ${(await res.json()).error}</p>`;
    $("banner").hidden = true;
    renderNav();
    return;
  }
  const changed = path !== state.path;
  state.path = path;
  state.page = await res.json();
  if (changed) state.view = "suggestion";
  document.title = state.page.title + " · Proseframe docs preview";
  $("page-path").textContent = repoPathOf(path);
  renderNav();
  await showReader();
  if (anchor) {
    const el = document.getElementById(anchor);
    if (el) el.scrollIntoView();
  } else if (changed) {
    $("main").scrollTop = 0;
  }
}

// Reading ----------------------------------------------------------------

async function showReader() {
  const { page } = state;
  const hasSuggestion = page.suggestion !== null;
  if (!hasSuggestion) state.view = "suggestion";
  $("banner").hidden = !hasSuggestion;
  $("banner-text").textContent =
    state.view === "original" ? "Showing the original" :
    state.view === "diff" ? "Showing the diff of your suggested changes" :
    "Showing your suggested changes";
  $("toggle-original-btn").textContent = state.view === "suggestion" ? "Show original" : "Show suggestion";
  $("diff-btn").hidden = state.view === "diff";

  const reader = $("reader");
  const diff = $("diff");
  if (state.view === "diff") {
    const text = await (await fetch("/api/diff?path=" + encodeURIComponent(state.path))).text();
    diff.innerHTML = "";
    for (const line of text.split("\n")) {
      const span = document.createElement("span");
      span.textContent = line + "\n";
      if (line.startsWith("@@")) span.className = "hunk";
      else if (line.startsWith("+") && !line.startsWith("+++")) span.className = "add";
      else if (line.startsWith("-") && !line.startsWith("---")) span.className = "del";
      diff.appendChild(span);
    }
    reader.hidden = true;
    diff.hidden = false;
  } else {
    render(hasSuggestion && state.view === "suggestion" ? page.suggestion : page.source, reader);
    reader.hidden = false;
    diff.hidden = true;
  }
}

// Editing ----------------------------------------------------------------

function isDirty() {
  return state.editing && $("source").value !== state.editBase;
}

function setEditing(on) {
  state.editing = on;
  $("toolbar-read").hidden = on;
  $("toolbar-edit").hidden = !on;
  $("editor").hidden = !on;
  if (on) {
    $("banner").hidden = true;
    $("reader").hidden = true;
    $("diff").hidden = true;
    const text = state.page.suggestion ?? state.page.source;
    state.editBase = text;
    $("source").value = text;
    render(text, $("preview"));
    updateDirty();
    $("source").focus();
  } else {
    showReader();
  }
}

function updateDirty() {
  $("dirty-note").textContent = isDirty() ? "Unsaved changes" : "";
}

let previewTimer = 0;
function onInput() {
  updateDirty();
  clearTimeout(previewTimer);
  previewTimer = setTimeout(() => render($("source").value, $("preview")), 120);
}

async function save() {
  if (!state.editing) return;
  const content = $("source").value;
  const res = await fetch("/api/suggest", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ path: state.path, content }),
  });
  const out = await res.json();
  if (!out.ok) {
    alert("Couldn’t save the suggestion: " + out.error);
    return;
  }
  state.page.suggestion = out.hasSuggestion ? content : null;
  state.view = "suggestion";
  setEditing(false);
  await loadTree();
}

function cancel() {
  if (isDirty() && !confirm("Discard your unsaved edits?")) return;
  setEditing(false);
}

async function discard() {
  if (!confirm("Discard your suggested changes to this page?")) return;
  await fetch("/api/discard", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ path: state.path }),
  });
  state.page.suggestion = null;
  state.view = "suggestion";
  await showReader();
  await loadTree();
}

// Wiring -----------------------------------------------------------------

let lastHash = location.hash;
async function onHashChange() {
  const { path, anchor } = parseHash();
  if (state.editing && path !== state.path) {
    if (isDirty() && !confirm("You have unsaved edits. Leave this page anyway?")) {
      history.replaceState(null, "", lastHash);
      return;
    }
    setEditing(false);
  }
  lastHash = location.hash;
  if (path !== state.path || !state.page) await loadPage(path, anchor);
  else if (anchor) document.getElementById(anchor)?.scrollIntoView();
}

async function main() {
  state.config = await (await fetch("/api/config")).json();
  await loadTree();
  window.addEventListener("hashchange", onHashChange);
  $("edit-btn").onclick = () => state.page && setEditing(true);
  $("save-btn").onclick = save;
  $("cancel-btn").onclick = cancel;
  $("discard-btn").onclick = discard;
  $("toggle-original-btn").onclick = () => {
    state.view = state.view === "suggestion" ? "original" : "suggestion";
    showReader();
  };
  $("diff-btn").onclick = () => {
    state.view = "diff";
    showReader();
  };
  $("source").addEventListener("input", onInput);
  $("source").addEventListener("keydown", (e) => {
    if (e.key === "Tab" && !e.metaKey && !e.ctrlKey && !e.altKey) {
      e.preventDefault();
      document.execCommand("insertText", false, "  ");
    }
  });
  document.addEventListener("keydown", (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      save();
    } else if (e.key === "Escape" && state.editing) {
      cancel();
    }
  });
  window.addEventListener("beforeunload", (e) => {
    if (isDirty()) {
      e.preventDefault();
      e.returnValue = "";
    }
  });
  await onHashChange();
}

main();
