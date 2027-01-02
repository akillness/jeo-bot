  /* ===== Workspace, Files, Diff, PR & Orca inspector (read-only) ===== */
  const WORKSPACE_I18N = {
    en: {
      wsTitle: "Workspace Inspector",
      wsBotLabel: "Bot",
      wsNoBot: "Select a bot to inspect its workspace.",
      wsTabInfo: "Workspace & Worktrees",
      wsTabFiles: "Files",
      wsTabDiff: "Diff",
      wsTabPr: "PR",
      wsTabOrca: "Orca",
      wsClose: "Close",
      wsRefresh: "Refresh",
      wsLoading: "Loading...",
      wsRetry: "Retry",
      wsUnavailable: "Not available right now.",
      wsEmpty: "Nothing to display.",
      wsErrorPrefix: "Failed to load",
      wsPath: "Path",
      wsBranch: "Branch",
      wsHead: "HEAD",
      wsDirty: "Dirty",
      wsClean: "Clean",
      wsRepo: "Repository",
      wsWorktrees: "Worktrees",
      wsNoWorktrees: "No worktrees reported.",
      wsFilesRoot: "Root",
      wsFilesEmpty: "No files in this directory.",
      wsFilesBack: "Up",
      wsFilesTruncated: "Content truncated for display.",
      wsFilesBinary: "Binary file preview is not supported.",
      wsFilesPick: "Select a file from the tree to preview.",
      wsDiffUnstaged: "Unstaged",
      wsDiffStaged: "Staged",
      wsDiffEmpty: "No changes.",
      wsDiffFiles: "Changed files",
      wsDiffTruncated: "Diff output truncated.",
      wsPrEmpty: "No pull request found for this branch.",
      wsPrTitle: "Pull Request",
      wsPrState: "State",
      wsPrBase: "Base",
      wsPrHead: "Head",
      wsPrChecks: "Checks",
      wsPrUrl: "Open PR",
      wsOrcaSurfaces: "Orca Read-Only Surfaces",
      wsOrcaEmpty: "Orca bridge is not connected or reported no surfaces.",
      wsOrcaDisabled: "Read-only policy active. Mutating commands (browser eval/exec/cookie, terminal send, plugin test/check/install) are blocked.",
      wsOrcaAvailable: "Available",
      wsOrcaUnavailable: "Unavailable"
    },
    ko: {
      wsTitle: "워크스페이스 탐색기",
      wsBotLabel: "봇",
      wsNoBot: "워크스페이스를 볼 봇을 선택하세요.",
      wsTabInfo: "워크스페이스·워크트리",
      wsTabFiles: "파일",
      wsTabDiff: "Diff",
      wsTabPr: "PR",
      wsTabOrca: "Orca",
      wsClose: "닫기",
      wsRefresh: "새로고침",
      wsLoading: "불러오는 중...",
      wsRetry: "다시 시도",
      wsUnavailable: "지금은 사용할 수 없습니다.",
      wsEmpty: "표시할 항목이 없습니다.",
      wsErrorPrefix: "불러오지 못했습니다",
      wsPath: "경로",
      wsBranch: "브랜치",
      wsHead: "HEAD",
      wsDirty: "변경 있음",
      wsClean: "깨끗함",
      wsRepo: "저장소",
      wsWorktrees: "워크트리",
      wsNoWorktrees: "보고된 워크트리가 없습니다.",
      wsFilesRoot: "루트",
      wsFilesEmpty: "이 디렉터리에 파일이 없습니다.",
      wsFilesBack: "상위",
      wsFilesTruncated: "미리보기 길이가 제한되어 일부만 표시됩니다.",
      wsFilesBinary: "바이너리 파일은 미리보기를 지원하지 않습니다.",
      wsFilesPick: "트리에서 파일을 선택하면 내용을 미리볼 수 있습니다.",
      wsDiffUnstaged: "스테이징 전",
      wsDiffStaged: "스테이징됨",
      wsDiffEmpty: "변경 사항이 없습니다.",
      wsDiffFiles: "변경된 파일",
      wsDiffTruncated: "Diff 출력이 일부 잘렸습니다.",
      wsPrEmpty: "이 브랜치에 대한 PR이 없습니다.",
      wsPrTitle: "Pull Request",
      wsPrState: "상태",
      wsPrBase: "대상",
      wsPrHead: "소스",
      wsPrChecks: "체크",
      wsPrUrl: "PR 열기",
      wsOrcaSurfaces: "Orca 읽기 전용 표면",
      wsOrcaEmpty: "Orca 브리지가 연결되지 않았거나 표시할 표면이 없습니다.",
      wsOrcaDisabled: "읽기 전용 정책이 적용되어 있습니다. 변경 명령(browser eval/exec/cookie, terminal send, plugin test/check/install)은 차단됩니다.",
      wsOrcaAvailable: "사용 가능",
      wsOrcaUnavailable: "사용 불가"
    }
  };
  Object.assign(I18N.en, WORKSPACE_I18N.en);
  Object.assign(I18N.ko, WORKSPACE_I18N.ko);

  const WS_TABS = ["info", "files", "diff", "pr", "orca"];
  const workspaceUi = {
    open: false,
    bot: "",
    tab: "info",
    dirPath: "",
    filePath: "",
    staged: false,
    seq: 0,
    container: null,
    overlay: null,
    lastData: null,
    lastFile: null,
    error: "",
    loading: false
  };

  function wsT(key) {
    const lang = state && state.lang === "ko" ? "ko" : "en";
    const dict = WORKSPACE_I18N[lang] || WORKSPACE_I18N.en;
    return dict[key] || WORKSPACE_I18N.en[key] || key;
  }

  function wsSafeUrl(raw) {
    const value = safeStr(raw).trim();
    if (!value) return "";
    if (/^https?:\/\//i.test(value)) return value;
    return "";
  }

  function wsDefaultBot() {
    if (workspaceUi.bot) return workspaceUi.bot;
    if (typeof state === "object" && state) {
      if (state.activeBot) return safeStr(state.activeBot);
      if (Array.isArray(state.bots) && state.bots.length > 0 && state.bots[0] && state.bots[0].slug) {
        return safeStr(state.bots[0].slug);
      }
    }
    return "";
  }

  function wsTabLabel(tab) {
    if (tab === "info") return wsT("wsTabInfo");
    if (tab === "files") return wsT("wsTabFiles");
    if (tab === "diff") return wsT("wsTabDiff");
    if (tab === "pr") return wsT("wsTabPr");
    return wsT("wsTabOrca");
  }

  function wsBuildUrl(tab, bot) {
    const qBot = bot ? "bot=" + encodeURIComponent(bot) : "";
    if (tab === "info") return "/api/ui/workspace/info" + (qBot ? "?" + qBot : "");
    if (tab === "files") {
      const params = [];
      if (bot) params.push("bot=" + encodeURIComponent(bot));
      if (workspaceUi.dirPath) params.push("path=" + encodeURIComponent(workspaceUi.dirPath));
      return "/api/ui/files/tree" + (params.length ? "?" + params.join("&") : "");
    }
    if (tab === "diff") {
      const params = [];
      if (bot) params.push("bot=" + encodeURIComponent(bot));
      params.push("staged=" + (workspaceUi.staged ? "1" : "0"));
      return "/api/ui/workspace/diff?" + params.join("&");
    }
    if (tab === "pr") return "/api/ui/workspace/pr" + (qBot ? "?" + qBot : "");
    return "/api/ui/orca/surfaces";
  }

  function wsJoinPath(dir, name) {
    const base = safeStr(dir).replace(/\/+$/, "");
    const leaf = safeStr(name).replace(/^\/+/, "");
    if (!base) return leaf;
    if (!leaf) return base;
    return base + "/" + leaf;
  }

  function wsParentPath(path) {
    const clean = safeStr(path).replace(/\/+$/, "");
    const idx = clean.lastIndexOf("/");
    return idx <= 0 ? "" : clean.slice(0, idx);
  }

  function wsKVRow(label, value, isMono) {
    const row = el("div", "ws-kv-row");
    row.appendChild(el("dt", "ws-kv-label", label));
    row.appendChild(el("dd", isMono ? "ws-kv-value ws-mono" : "ws-kv-value", safeStr(value) || "—"));
    return row;
  }

  function wsNotice(text, tone) {
    const cls = "ws-notice" + (tone ? " is-" + tone : "");
    const box = el("div", cls, text);
    if (tone === "error") box.setAttribute("role", "alert");
    return box;
  }

  function wsRenderInfo(body, data) {
    if (!data || typeof data !== "object") {
      body.appendChild(wsNotice(wsT("wsEmpty"), "muted"));
      return;
    }
    if (data.available === false) {
      body.appendChild(wsNotice(safeStr(data.reason || data.message || wsT("wsUnavailable")), "warn"));
      return;
    }
    const list = el("dl", "ws-kv");
    const rootPath = data.path || data.workspace || data.coding_workspace || data.root || "";
    const repo = data.repo || data.repository || data.repo_root || "";
    const branch = data.branch || data.head_branch || "";
    const head = data.head || data.commit || data.sha || "";
    const dirtyVal = typeof data.dirty === "boolean" ? (data.dirty ? wsT("wsDirty") : wsT("wsClean")) : "";
    if (rootPath) list.appendChild(wsKVRow(wsT("wsPath"), rootPath, true));
    if (repo) list.appendChild(wsKVRow(wsT("wsRepo"), repo, true));
    if (branch) list.appendChild(wsKVRow(wsT("wsBranch"), branch, true));
    if (head) list.appendChild(wsKVRow(wsT("wsHead"), head, true));
    if (dirtyVal) list.appendChild(wsKVRow(wsT("wsDirty"), dirtyVal, false));
    if (list.childNodes.length > 0) body.appendChild(list);

    const worktrees = Array.isArray(data.worktrees) ? data.worktrees : [];
    const section = el("section", "ws-section");
    section.appendChild(el("h3", "ws-section-title", wsT("wsWorktrees")));
    if (worktrees.length === 0) {
      section.appendChild(wsNotice(wsT("wsNoWorktrees"), "muted"));
    } else {
      const ul = el("ul", "ws-list");
      worktrees.forEach(function (wt) {
        const li = el("li", "ws-list-item");
        if (wt && typeof wt === "object") {
          const headLine = el("div", "ws-item-head");
          headLine.appendChild(el("span", "ws-mono ws-item-title", safeStr(wt.branch || wt.name || wt.path || "—")));
          if (wt.current || wt.active) headLine.appendChild(el("span", "ws-badge is-accent", "active"));
          if (wt.dirty === true) headLine.appendChild(el("span", "ws-badge is-warn", wsT("wsDirty")));
          li.appendChild(headLine);
          if (wt.path) li.appendChild(el("div", "ws-mono ws-item-sub", safeStr(wt.path)));
          if (wt.head || wt.sha) li.appendChild(el("div", "ws-mono ws-item-sub", safeStr(wt.head || wt.sha)));
        } else {
          li.appendChild(el("span", "ws-mono", safeStr(wt)));
        }
        ul.appendChild(li);
      });
      section.appendChild(ul);
    }
    body.appendChild(section);
  }

  function wsRenderFiles(body, data, container) {
    if (!data || typeof data !== "object") {
      body.appendChild(wsNotice(wsT("wsEmpty"), "muted"));
      return;
    }
    if (data.available === false) {
      body.appendChild(wsNotice(safeStr(data.reason || data.message || wsT("wsUnavailable")), "warn"));
      return;
    }
    const split = el("div", "ws-files-split");
    const treeCol = el("div", "ws-tree-col");
    const previewCol = el("div", "ws-preview-col");

    const crumb = el("div", "ws-crumb");
    const upBtn = el("button", "btn btn-ghost btn-xs", wsT("wsFilesBack"));
    upBtn.type = "button";
    upBtn.disabled = !workspaceUi.dirPath;
    upBtn.addEventListener("click", function () {
      workspaceUi.dirPath = wsParentPath(workspaceUi.dirPath);
      wsLoadTab(container);
    });
    crumb.appendChild(upBtn);
    crumb.appendChild(el("span", "ws-mono ws-crumb-path", workspaceUi.dirPath || wsT("wsFilesRoot")));
    treeCol.appendChild(crumb);

    const entries = Array.isArray(data.entries) ? data.entries : (Array.isArray(data.items) ? data.items : (Array.isArray(data.files) ? data.files : []));
    if (entries.length === 0) {
      treeCol.appendChild(wsNotice(wsT("wsFilesEmpty"), "muted"));
    } else {
      const ul = el("ul", "ws-tree-list");
      entries.forEach(function (entry) {
        const isObj = entry && typeof entry === "object";
        const name = isObj ? safeStr(entry.name || entry.path) : safeStr(entry);
        const kind = isObj ? safeStr(entry.kind || entry.type || (entry.is_dir ? "dir" : "file")) : "file";
        const isDir = kind === "dir" || kind === "directory" || (isObj && Boolean(entry.is_dir));
        const entryPath = (isObj && entry.path) ? safeStr(entry.path) : wsJoinPath(workspaceUi.dirPath, name);
        const li = el("li", "ws-tree-item");
        const btn = el("button", "ws-tree-btn" + (isDir ? " is-dir" : "") + (workspaceUi.filePath === entryPath ? " is-selected" : ""), "");
        btn.type = "button";
        btn.appendChild(el("span", "ws-tree-kind", isDir ? "▸" : "·"));
        btn.appendChild(el("span", "ws-mono ws-tree-name", name));
        btn.addEventListener("click", function () {
          if (isDir) {
            workspaceUi.dirPath = entryPath;
            workspaceUi.filePath = "";
            workspaceUi.lastFile = null;
            wsLoadTab(container);
          } else {
            workspaceUi.filePath = entryPath;
            wsLoadFile(entryPath, container);
          }
        });
        li.appendChild(btn);
        ul.appendChild(li);
      });
      treeCol.appendChild(ul);
    }

    if (workspaceUi.lastFile) {
      const fileData = workspaceUi.lastFile;
      const head = el("div", "ws-preview-head");
      head.appendChild(el("span", "ws-mono ws-preview-path", safeStr(fileData.path || workspaceUi.filePath)));
      previewCol.appendChild(head);
      if (fileData.binary) {
        previewCol.appendChild(wsNotice(wsT("wsFilesBinary"), "warn"));
      } else {
        if (fileData.truncated) previewCol.appendChild(wsNotice(wsT("wsFilesTruncated"), "warn"));
        const pre = el("pre", "ws-code");
        const code = el("code", "", safeStr(fileData.content || fileData.text || ""));
        pre.appendChild(code);
        previewCol.appendChild(pre);
      }
    } else {
      previewCol.appendChild(wsNotice(wsT("wsFilesPick"), "muted"));
    }

    split.appendChild(treeCol);
    split.appendChild(previewCol);
    body.appendChild(split);
  }

  function wsRenderDiff(body, data, container) {
    const controls = el("div", "ws-subtabs");
    [false, true].forEach(function (isStaged) {
      const btn = el("button", "ws-subtab" + (workspaceUi.staged === isStaged ? " is-active" : ""), wsT(isStaged ? "wsDiffStaged" : "wsDiffUnstaged"));
      btn.type = "button";
      btn.setAttribute("aria-pressed", workspaceUi.staged === isStaged ? "true" : "false");
      btn.addEventListener("click", function () {
        if (workspaceUi.staged === isStaged) return;
        workspaceUi.staged = isStaged;
        wsLoadTab(container);
      });
      controls.appendChild(btn);
    });
    body.appendChild(controls);

    if (!data || typeof data !== "object") {
      body.appendChild(wsNotice(wsT("wsDiffEmpty"), "muted"));
      return;
    }
    if (data.available === false) {
      body.appendChild(wsNotice(safeStr(data.reason || data.message || wsT("wsUnavailable")), "warn"));
      return;
    }
    const files = Array.isArray(data.files) ? data.files : [];
    const patch = safeStr(data.diff || data.patch || data.content || "");
    if (files.length === 0 && !patch.trim()) {
      body.appendChild(wsNotice(wsT("wsDiffEmpty"), "muted"));
      return;
    }
    if (data.truncated) body.appendChild(wsNotice(wsT("wsDiffTruncated"), "warn"));
    if (files.length > 0) {
      const section = el("section", "ws-section");
      section.appendChild(el("h3", "ws-section-title", wsT("wsDiffFiles")));
      const ul = el("ul", "ws-list");
      files.forEach(function (f) {
        const li = el("li", "ws-list-item ws-mono");
        if (f && typeof f === "object") {
          const status = safeStr(f.status || "");
          li.textContent = (status ? status + " " : "") + safeStr(f.path || f.name || "");
        } else {
          li.textContent = safeStr(f);
        }
        ul.appendChild(li);
      });
      section.appendChild(ul);
      body.appendChild(section);
    }
    if (patch.trim()) {
      const pre = el("pre", "ws-code ws-diff");
      patch.split("\n").forEach(function (line) {
        let cls = "ws-diff-line";
        if (line.indexOf("+++") === 0 || line.indexOf("---") === 0 || line.indexOf("diff ") === 0 || line.indexOf("@@") === 0) {
          cls += " is-hunk";
        } else if (line.indexOf("+") === 0) {
          cls += " is-add";
        } else if (line.indexOf("-") === 0) {
          cls += " is-del";
        }
        pre.appendChild(el("div", cls, line));
      });
      body.appendChild(pre);
    }
  }

  function wsRenderPr(body, data) {
    if (!data || typeof data !== "object") {
      body.appendChild(wsNotice(wsT("wsPrEmpty"), "muted"));
      return;
    }
    if (data.available === false) {
      body.appendChild(wsNotice(safeStr(data.reason || data.message || wsT("wsUnavailable")), "warn"));
      return;
    }
    const pr = data.pr && typeof data.pr === "object" ? data.pr : data;
    const title = safeStr(pr.title || "");
    const url = wsSafeUrl(pr.url || pr.html_url || "");
    if (!title && !pr.number && !url) {
      body.appendChild(wsNotice(wsT("wsPrEmpty"), "muted"));
      return;
    }
    const head = el("div", "ws-pr-head");
    const heading = (pr.number ? "#" + safeStr(pr.number) + " " : "") + (title || wsT("wsPrTitle"));
    head.appendChild(el("h3", "ws-section-title", heading));
    if (url) {
      const link = el("a", "btn btn-ghost btn-xs", wsT("wsPrUrl"));
      link.href = url;
      link.target = "_blank";
      link.rel = "noopener noreferrer";
      head.appendChild(link);
    }
    body.appendChild(head);

    const list = el("dl", "ws-kv");
    if (pr.state) list.appendChild(wsKVRow(wsT("wsPrState"), pr.state, false));
    if (pr.base || pr.base_branch) list.appendChild(wsKVRow(wsT("wsPrBase"), pr.base || pr.base_branch, true));
    if (pr.head || pr.head_branch) list.appendChild(wsKVRow(wsT("wsPrHead"), pr.head || pr.head_branch, true));
    if (list.childNodes.length > 0) body.appendChild(list);

    const checks = Array.isArray(pr.checks) ? pr.checks : [];
    if (checks.length > 0) {
      const section = el("section", "ws-section");
      section.appendChild(el("h3", "ws-section-title", wsT("wsPrChecks")));
      const ul = el("ul", "ws-list");
      checks.forEach(function (chk) {
        const li = el("li", "ws-list-item");
        if (chk && typeof chk === "object") {
          const name = safeStr(chk.name || chk.context || "—");
          const result = safeStr(chk.conclusion || chk.state || chk.status || "");
          li.appendChild(el("span", "ws-item-title", name));
          if (result) {
            const tone = /success|pass/i.test(result) ? "is-ok" : (/fail|error/i.test(result) ? "is-err" : "is-warn");
            li.appendChild(el("span", "ws-badge " + tone, result));
          }
        } else {
          li.appendChild(el("span", "", safeStr(chk)));
        }
        ul.appendChild(li);
      });
      section.appendChild(ul);
      body.appendChild(section);
    }
  }

  function wsRenderOrca(body, data) {
    body.appendChild(wsNotice(wsT("wsOrcaDisabled"), "info"));
    if (!data || typeof data !== "object") {
      body.appendChild(wsNotice(wsT("wsOrcaEmpty"), "muted"));
      return;
    }
    const surfaces = Array.isArray(data.surfaces) ? data.surfaces : (Array.isArray(data.items) ? data.items : []);
    if (data.available === false && surfaces.length === 0) {
      body.appendChild(wsNotice(safeStr(data.reason || data.message || wsT("wsOrcaEmpty")), "warn"));
      return;
    }
    if (surfaces.length === 0) {
      body.appendChild(wsNotice(wsT("wsOrcaEmpty"), "muted"));
      return;
    }
    const section = el("section", "ws-section");
    section.appendChild(el("h3", "ws-section-title", wsT("wsOrcaSurfaces")));
    const ul = el("ul", "ws-list");
    surfaces.forEach(function (surface) {
      const li = el("li", "ws-list-item");
      if (surface && typeof surface === "object") {
        const headLine = el("div", "ws-item-head");
        headLine.appendChild(el("span", "ws-mono ws-item-title", safeStr(surface.name || surface.id || surface.kind || "—")));
        if (typeof surface.available === "boolean") {
          headLine.appendChild(el("span", "ws-badge " + (surface.available ? "is-ok" : "is-warn"), wsT(surface.available ? "wsOrcaAvailable" : "wsOrcaUnavailable")));
        }
        if (surface.mode) headLine.appendChild(el("span", "ws-badge is-accent", safeStr(surface.mode)));
        li.appendChild(headLine);
        if (surface.description) li.appendChild(el("div", "ws-item-sub", safeStr(surface.description)));
        if (surface.endpoint) li.appendChild(el("div", "ws-mono ws-item-sub", safeStr(surface.endpoint)));
      } else {
        li.appendChild(el("span", "ws-mono", safeStr(surface)));
      }
      ul.appendChild(li);
    });
    section.appendChild(ul);
    body.appendChild(section);
  }

  function renderWorkspacePanel(container, options) {
    if (!container) return;
    const opts = options || {};
    if (opts.bot !== undefined) workspaceUi.bot = safeStr(opts.bot);
    if (opts.tab && WS_TABS.indexOf(opts.tab) >= 0) workspaceUi.tab = opts.tab;
    workspaceUi.container = container;

    const bot = wsDefaultBot();
    clearNode(container);
    const panel = el("div", "ws-panel");

    const header = el("div", "ws-header");
    const titleWrap = el("div", "ws-title-wrap");
    titleWrap.appendChild(el("h2", "ws-title", wsT("wsTitle")));
    if (bot) titleWrap.appendChild(el("span", "ws-bot-pill ws-mono", wsT("wsBotLabel") + ": " + bot));
    header.appendChild(titleWrap);

    const actions = el("div", "ws-header-actions");
    const refreshBtn = el("button", "btn btn-ghost btn-xs", wsT("wsRefresh"));
    refreshBtn.type = "button";
    refreshBtn.addEventListener("click", function () { wsLoadTab(container); });
    actions.appendChild(refreshBtn);
    if (opts.onClose) {
      const closeBtn = el("button", "btn btn-ghost btn-xs", wsT("wsClose"));
      closeBtn.type = "button";
      closeBtn.addEventListener("click", opts.onClose);
      actions.appendChild(closeBtn);
    }
    header.appendChild(actions);
    panel.appendChild(header);

    const tabBar = el("div", "ws-tabs");
    tabBar.setAttribute("role", "tablist");
    WS_TABS.forEach(function (tab) {
      const btn = el("button", "ws-tab" + (workspaceUi.tab === tab ? " is-active" : ""), wsTabLabel(tab));
      btn.type = "button";
      btn.setAttribute("role", "tab");
      btn.setAttribute("aria-selected", workspaceUi.tab === tab ? "true" : "false");
      btn.addEventListener("click", function () {
        if (workspaceUi.tab === tab) return;
        workspaceUi.tab = tab;
        workspaceUi.error = "";
        workspaceUi.lastData = null;
        wsLoadTab(container);
      });
      tabBar.appendChild(btn);
    });
    panel.appendChild(tabBar);

    const body = el("div", "ws-body");
    if (workspaceUi.tab !== "orca" && !bot) {
      body.appendChild(wsNotice(wsT("wsNoBot"), "muted"));
    } else if (workspaceUi.loading) {
      body.appendChild(wsNotice(wsT("wsLoading"), "muted"));
    } else if (workspaceUi.error) {
      body.appendChild(wsNotice(workspaceUi.error, "error"));
      const retry = el("button", "btn btn-ghost btn-xs ws-retry-btn", wsT("wsRetry"));
      retry.type = "button";
      retry.addEventListener("click", function () { wsLoadTab(container); });
      body.appendChild(retry);
    } else if (workspaceUi.tab === "info") {
      wsRenderInfo(body, workspaceUi.lastData);
    } else if (workspaceUi.tab === "files") {
      wsRenderFiles(body, workspaceUi.lastData, container);
    } else if (workspaceUi.tab === "diff") {
      wsRenderDiff(body, workspaceUi.lastData, container);
    } else if (workspaceUi.tab === "pr") {
      wsRenderPr(body, workspaceUi.lastData);
    } else {
      wsRenderOrca(body, workspaceUi.lastData);
    }
    panel.appendChild(body);
    container.appendChild(panel);
  }

  async function wsLoadTab(container) {
    const target = container || workspaceUi.container;
    if (!target) return;
    const bot = wsDefaultBot();
    if (workspaceUi.tab !== "orca" && !bot) {
      workspaceUi.loading = false;
      workspaceUi.error = "";
      workspaceUi.lastData = null;
      renderWorkspacePanel(target);
      return;
    }
    const seq = ++workspaceUi.seq;
    workspaceUi.loading = true;
    workspaceUi.error = "";
    renderWorkspacePanel(target);
    const res = await apiFetch(wsBuildUrl(workspaceUi.tab, bot));
    if (seq !== workspaceUi.seq) return;
    workspaceUi.loading = false;
    if (res.status === 401) {
      if (typeof showAuthOverlay === "function") showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      workspaceUi.lastData = null;
      workspaceUi.error = wsT("wsErrorPrefix") + ": " + extractErrMsg(res.data, res.status);
      renderWorkspacePanel(target);
      return;
    }
    workspaceUi.lastData = res.data;
    renderWorkspacePanel(target);
  }

  async function wsLoadFile(path, container) {
    const target = container || workspaceUi.container;
    const bot = wsDefaultBot();
    if (!target || !bot || !path) return;
    const seq = ++workspaceUi.seq;
    const res = await apiFetch("/api/ui/files/read?bot=" + encodeURIComponent(bot) + "&path=" + encodeURIComponent(path));
    if (seq !== workspaceUi.seq) return;
    if (res.status === 401) {
      if (typeof showAuthOverlay === "function") showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      workspaceUi.lastFile = { path: path, content: wsT("wsErrorPrefix") + ": " + extractErrMsg(res.data, res.status) };
      renderWorkspacePanel(target);
      return;
    }
    workspaceUi.lastFile = res.data && typeof res.data === "object" ? res.data : { path: path, content: "" };
    renderWorkspacePanel(target);
  }

  function wsCloseOverlay() {
    workspaceUi.open = false;
    if (workspaceUi.overlay && workspaceUi.overlay.parentNode) {
      workspaceUi.overlay.parentNode.removeChild(workspaceUi.overlay);
    }
    workspaceUi.overlay = null;
    workspaceUi.container = null;
  }

  function openWorkspacePanel(botSlug, tab) {
    if (botSlug !== undefined) workspaceUi.bot = safeStr(botSlug);
    if (tab && WS_TABS.indexOf(tab) >= 0) workspaceUi.tab = tab;
    workspaceUi.dirPath = "";
    workspaceUi.filePath = "";
    workspaceUi.lastFile = null;
    workspaceUi.error = "";
    workspaceUi.open = true;

    let overlay = byId("ws-overlay");
    if (!overlay) {
      overlay = el("div", "ws-overlay");
      overlay.id = "ws-overlay";
      overlay.setAttribute("role", "dialog");
      overlay.setAttribute("aria-modal", "true");
      overlay.setAttribute("aria-label", wsT("wsTitle"));
      overlay.addEventListener("click", function (ev) {
        if (ev.target === overlay) wsCloseOverlay();
      });
      const dialog = el("div", "ws-dialog");
      dialog.id = "ws-dialog";
      overlay.appendChild(dialog);
      document.body.appendChild(overlay);
    }
    const dialog = byId("ws-dialog");
    workspaceUi.overlay = overlay;
    workspaceUi.container = dialog;
    renderWorkspacePanel(dialog, { onClose: wsCloseOverlay });
    wsLoadTab(dialog);
  }
  /* ===== Workspace inspector: end ===== */
