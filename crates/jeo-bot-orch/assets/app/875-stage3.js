  /* --- Stage 3 UI: Plugins v2 & Cross-OS Sandbox --- */
  const STAGE3_I18N = {
    en: {
      s3DrawerTitle: "Plugins & Sandbox",
      s3SandboxTitle: "Sandbox",
      s3SandboxTip: "Controls OS isolation for local commands. Off skips limits; Observe warns; Enforce blocks.",
      s3ModeOff: "Off",
      s3ModeObserve: "Observe",
      s3ModeEnforce: "Enforce",
      s3CheckBtn: "Check",
      s3CheckOk: "Sandbox self-check passed.",
      s3CheckFail: "Sandbox self-check reported an issue.",
      s3PluginsTitle: "Plugins",
      s3PluginsTip: "Signed manifest extensions with SHA-256 pinning, lint checks, and sandbox limits.",
      s3InstallBtn: "Install plugin",
      s3InstallFolder: "Folder",
      s3InstallManifest: "Manifest JSON",
      s3InstallFolderPh: "Absolute plugin folder path",
      s3InstallManifestPh: "{\"manifest_version\":2,\"slug\":\"demo\",...}",
      s3InstallSubmit: "Install",
      s3InstalledMsg: "Plugin installed.",
      s3EmptyPlugins: "No plugins installed yet.",
      s3VerifyBtn: "Verify",
      s3EnableBtn: "Enable",
      s3DisableBtn: "Disable",
      s3RemoveBtn: "Remove",
      s3VerifiedOk: "SHA-256 verified.",
      s3VerifiedFail: "Integrity check failed; plugin quarantined."
    },
    ko: {
      s3DrawerTitle: "플러그인 및 샌드박스",
      s3SandboxTitle: "샌드박스",
      s3SandboxTip: "로컬 명령의 OS 격리를 제어합니다. 끔은 미적용, 관찰은 경고, 강제는 차단합니다.",
      s3ModeOff: "끔",
      s3ModeObserve: "관찰",
      s3ModeEnforce: "강제",
      s3CheckBtn: "점검",
      s3CheckOk: "샌드박스 자체 점검을 통과했습니다.",
      s3CheckFail: "샌드박스 점검에서 문제가 발견되었습니다.",
      s3PluginsTitle: "플러그인",
      s3PluginsTip: "SHA-256 고정, 보안 린트, 샌드박스 한도가 적용되는 매니페스트 확장입니다.",
      s3InstallBtn: "플러그인 설치",
      s3InstallFolder: "폴더",
      s3InstallManifest: "매니페스트 JSON",
      s3InstallFolderPh: "플러그인 폴더 절대 경로",
      s3InstallManifestPh: "{\"manifest_version\":2,\"slug\":\"demo\",...}",
      s3InstallSubmit: "설치",
      s3InstalledMsg: "플러그인을 설치했습니다.",
      s3EmptyPlugins: "아직 설치된 플러그인이 없습니다.",
      s3VerifyBtn: "검증",
      s3EnableBtn: "켜기",
      s3DisableBtn: "끄기",
      s3RemoveBtn: "제거",
      s3VerifiedOk: "SHA-256 검증을 통과했습니다.",
      s3VerifiedFail: "무결성 검증 실패로 격리되었습니다."
    }
  };
  Object.assign(I18N.en, STAGE3_I18N.en);
  Object.assign(I18N.ko, STAGE3_I18N.ko);

  const s3Ui = {
    open: false,
    installOpen: false,
    installMode: "folder",
    installSource: "",
    plugins: [],
    sandboxStatus: null
  };

  async function loadStage3Data() {
    if (!state.authenticated) return;
    const [pRes, sRes] = await Promise.all([
      apiFetch("/api/ui/plugins"),
      apiFetch("/api/ui/sandbox/status")
    ]);
    if (pRes.ok && pRes.data) {
      s3Ui.plugins = Array.isArray(pRes.data.plugins) ? pRes.data.plugins : [];
    }
    if (sRes.ok && sRes.data && sRes.data.status) {
      s3Ui.sandboxStatus = sRes.data.status;
    }
    renderPluginsSandboxDrawer();
  }

  function renderPluginsSandboxDrawer() {
    const box = dom.pluginsSandboxDrawer;
    if (!box) return;
    clearNode(box);
    const fold = el("details", "page-fold sa-ws-fold");
    fold.open = s3Ui.open;
    fold.addEventListener("toggle", function () { s3Ui.open = fold.open; });
    const count = s3Ui.plugins.length;
    fold.appendChild(el("summary", "page-fold-head", t("s3DrawerTitle") + " (" + count + ")"));

    const body = el("div", "sa-ws-body");
    const sbBar = el("div", "sa-bar");
    sbBar.appendChild(saHeaderWithTip(t("s3SandboxTitle"), "s3SandboxTip"));
    const st = s3Ui.sandboxStatus || {};
    const backendName = safeStr(st.backend || "none");
    sbBar.appendChild(el("span", st.backend_available ? "badge badge-live" : "badge badge-confirm", backendName));
    body.appendChild(sbBar);

    const modeRow = el("div", "sa-conn-acts");
    const curMode = safeStr(st.mode || "observe");
    [["off", "s3ModeOff"], ["observe", "s3ModeObserve"], ["enforce", "s3ModeEnforce"]].forEach(function (spec) {
      const active = curMode === spec[0];
      const btn = makeButton("s3-sb-mode:" + spec[0], active ? "btn-primary btn-xs" : "btn-ghost btn-xs", t(spec[1]), async function () {
        if (!state.isOwner) return;
        const res = await apiFetch("/api/ui/sandbox/mode", { method: "POST", body: { mode: spec[0] } });
        if (res.ok && res.data && res.data.status) {
          s3Ui.sandboxStatus = res.data.status;
          renderPluginsSandboxDrawer();
        } else {
          showToast(extractErrMsg(res.data, res.status), "error");
        }
      }, !state.isOwner);
      btn.setAttribute("aria-pressed", active ? "true" : "false");
      modeRow.appendChild(btn);
    });
    if (state.isOwner) {
      modeRow.appendChild(makeButton("s3-sb-check", "btn-ghost btn-xs", t("s3CheckBtn"), async function () {
        const res = await apiFetch("/api/ui/sandbox/check", { method: "POST", body: {} });
        if (res.ok && res.data) {
          showToast(t(res.data.ok ? "s3CheckOk" : "s3CheckFail"), res.data.ok ? "success" : "warn");
        } else {
          showToast(extractErrMsg(res.data, res.status), "error");
        }
      }));
    }
    body.appendChild(modeRow);

    const plBar = el("div", "sa-bar");
    plBar.appendChild(saHeaderWithTip(t("s3PluginsTitle"), "s3PluginsTip"));
    if (state.isOwner) {
      plBar.appendChild(makeButton("s3-plg-install-toggle", "btn-primary btn-xs", t("s3InstallBtn"), function () {
        s3Ui.installOpen = !s3Ui.installOpen;
        renderPluginsSandboxDrawer();
      }));
    }
    body.appendChild(plBar);

    if (s3Ui.installOpen && state.isOwner) {
      const pop = el("div", "glass-card sa-popover");
      const tabs = el("div", "sa-tabs");
      [["folder", "s3InstallFolder"], ["manifest", "s3InstallManifest"]].forEach(function (spec) {
        const active = s3Ui.installMode === spec[0];
        const btn = makeButton("s3-plg-mode:" + spec[0], active ? "btn-primary btn-xs" : "btn-ghost btn-xs", t(spec[1]), function () {
          s3Ui.installMode = spec[0];
          renderPluginsSandboxDrawer();
        });
        btn.setAttribute("aria-pressed", active ? "true" : "false");
        tabs.appendChild(btn);
      });
      pop.appendChild(tabs);
      const srcEl = s3Ui.installMode === "manifest" ? el("textarea", "text-input sa-textarea") : el("input", "text-input");
      if (s3Ui.installMode !== "manifest") srcEl.type = "text";
      srcEl.value = s3Ui.installSource;
      srcEl.placeholder = t(s3Ui.installMode === "manifest" ? "s3InstallManifestPh" : "s3InstallFolderPh");
      srcEl.addEventListener("input", function () { s3Ui.installSource = srcEl.value; });
      pop.appendChild(srcEl);
      const foot = el("div", "sa-foot");
      foot.appendChild(makeButton("s3-plg-submit", "btn-primary btn-xs", t("s3InstallSubmit"), async function () {
        const res = await apiFetch("/api/ui/plugins/install", {
          method: "POST",
          body: { source_kind: s3Ui.installMode, source: s3Ui.installSource }
        });
        if (!res.ok) {
          showToast(extractErrMsg(res.data, res.status), "error");
          return;
        }
        s3Ui.installOpen = false;
        s3Ui.installSource = "";
        showToast(t("s3InstalledMsg"), "success");
        await loadStage3Data();
      }));
      pop.appendChild(foot);
      body.appendChild(pop);
    }

    if (s3Ui.plugins.length === 0) {
      body.appendChild(el("p", "form-hint", t("s3EmptyPlugins")));
    } else {
      const list = el("ul", "ev-list");
      s3Ui.plugins.forEach(function (plg) {
        const row = el("li", "ev-row sa-skill-row");
        const top = el("div", "ev-row-top");
        top.appendChild(el("strong", "", safeStr(plg.name || plg.slug) + " v" + safeStr(plg.version)));
        top.appendChild(el("span", plg.state === "active" ? "badge badge-live" : "badge badge-neutral", safeStr(plg.state)));
        top.appendChild(el("span", plg.lint_status === "clean" ? "badge badge-live" : "badge badge-confirm", safeStr(plg.lint_status)));
        row.appendChild(top);
        if (state.isOwner) {
          const acts = el("div", "sa-conn-acts");
          acts.appendChild(makeButton("s3-plg-tog:" + plg.slug, plg.enabled ? "btn-primary btn-xs" : "btn-ghost btn-xs", t(plg.enabled ? "s3DisableBtn" : "s3EnableBtn"), async function () {
            const ep = plg.enabled ? "/api/ui/plugins/disable" : "/api/ui/plugins/enable";
            const res = await apiFetch(ep, { method: "POST", body: { slug: plg.slug } });
            if (res.ok) await loadStage3Data();
            else showToast(extractErrMsg(res.data, res.status), "error");
          }));
          acts.appendChild(makeButton("s3-plg-ver:" + plg.slug, "btn-ghost btn-xs", t("s3VerifyBtn"), async function () {
            const res = await apiFetch("/api/ui/plugins/verify", { method: "POST", body: { slug: plg.slug } });
            if (res.ok && res.data) {
              showToast(t(res.data.ok ? "s3VerifiedOk" : "s3VerifiedFail"), res.data.ok ? "success" : "error");
              await loadStage3Data();
            } else {
              showToast(extractErrMsg(res.data, res.status), "error");
            }
          }));
          acts.appendChild(makeButton("s3-plg-rm:" + plg.slug, "btn-ghost btn-xs", t("s3RemoveBtn"), async function () {
            const res = await apiFetch("/api/ui/plugins/rm", { method: "POST", body: { slug: plg.slug } });
            if (res.ok) await loadStage3Data();
            else showToast(extractErrMsg(res.data, res.status), "error");
          }));
          row.appendChild(acts);
        }
        list.appendChild(row);
      });
      body.appendChild(list);
    }

    fold.appendChild(body);
    box.appendChild(fold);
  }
