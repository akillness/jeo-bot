  /* --- Phase S4-C UI: Remote PC Companion Link --- */
  const PC_LINK_I18N = {
    en: {
      pclTitle: "Companion PCs",
      pclTip: "Pair your own computer over outbound HTTPS with strict local folder and browser rules.",
      pclLabelPh: "PC name (e.g. Studio Mac)",
      pclMintBtn: "New pair code",
      pclCodeLabel: "Pair code",
      pclUriLabel: "Link URI",
      pclEmpty: "No companion PCs paired yet.",
      pclBrowser: "Browser",
      pclFolder: "Folder",
      pclStatus: "Status",
      pclAuto: "Autostart",
      pclApprove: "Approval",
      pclSaveBtn: "Save rules",
      pclRevokeBtn: "Disconnect",
      pclSaved: "Updated companion PC rules.",
      pclRevoked: "Disconnected companion PC.",
      pclJobsTitle: "Recent remote jobs",
      pclJobsEmpty: "No remote jobs recorded yet.",
      pclReceiptYes: "OOB receipt",
      pclReceiptNo: "No receipt",
      pclParted: "Remembered parted"
    },
    ko: {
      pclTitle: "연결된 PC",
      pclTip: "외부 포트를 열지 않고 엄격한 폴더 및 브라우저 규칙으로 내 PC를 연결합니다.",
      pclLabelPh: "PC 이름 (예: 작업용 맥)",
      pclMintBtn: "페어링 코드 발급",
      pclCodeLabel: "페어링 코드",
      pclUriLabel: "연결 URI",
      pclEmpty: "아직 연결된 PC가 없습니다.",
      pclBrowser: "브라우저",
      pclFolder: "폴더",
      pclStatus: "상태",
      pclAuto: "자동 실행",
      pclApprove: "승인 경로",
      pclSaveBtn: "규칙 저장",
      pclRevokeBtn: "연결 해제",
      pclSaved: "PC 권한 규칙을 저장했습니다.",
      pclRevoked: "PC 연결을 해제했습니다.",
      pclJobsTitle: "최근 원격 작업",
      pclJobsEmpty: "기록된 원격 작업이 없습니다.",
      pclReceiptYes: "승인 영수증",
      pclReceiptNo: "영수증 없음",
      pclParted: "기억된 해제 기기"
    }
  };
  Object.assign(I18N.en, PC_LINK_I18N.en);
  Object.assign(I18N.ko, PC_LINK_I18N.ko);

  const pcLinkUi = {
    devices: [],
    jobs: [],
    partedCount: 0,
    lastPair: null,
    labelDraft: ""
  };

  async function loadPcLinkData() {
    if (!state.authenticated) return;
    const res = await apiFetch("/api/ui/pc-link/devices");
    if (res.ok && res.data) {
      pcLinkUi.devices = Array.isArray(res.data.devices) ? res.data.devices : [];
      pcLinkUi.jobs = Array.isArray(res.data.jobs) ? res.data.jobs : [];
      pcLinkUi.partedCount = Number(res.data.parted_count || 0);
      renderPcLinkPanel();
    }
  }

  function makePclCheck(labelText, checked) {
    const wrap = el("label", "pcl-check");
    const input = document.createElement("input");
    input.type = "checkbox";
    input.checked = Boolean(checked);
    wrap.appendChild(input);
    wrap.appendChild(el("span", "", labelText));
    return { wrap: wrap, input: input };
  }

  function makePclSelect(labelText, options, currentValue) {
    const wrap = el("label", "pcl-field");
    wrap.appendChild(el("span", "pcl-field-lbl", labelText));
    const sel = document.createElement("select");
    sel.className = "input pcl-select";
    options.forEach(function (optVal) {
      const opt = document.createElement("option");
      opt.value = optVal;
      opt.textContent = optVal;
      if (optVal === currentValue) opt.selected = true;
      sel.appendChild(opt);
    });
    wrap.appendChild(sel);
    return { wrap: wrap, select: sel };
  }

  function renderPcLinkPanel() {
    const box = dom.pcLinkPanel;
    if (!box) return;
    clearNode(box);

    const card = el("div", "glass-card pcl-card");
    const head = el("div", "pcl-head");
    head.appendChild(saHeaderWithTip(t("pclTitle"), "pclTip"));
    if (pcLinkUi.partedCount > 0) {
      head.appendChild(el("span", "badge badge-neutral", t("pclParted") + ": " + pcLinkUi.partedCount));
    }
    card.appendChild(head);

    if (state.isOwner) {
      const mintRow = el("div", "pcl-mint-row");
      const labelInput = document.createElement("input");
      labelInput.type = "text";
      labelInput.className = "input pcl-input";
      labelInput.placeholder = t("pclLabelPh");
      labelInput.value = pcLinkUi.labelDraft;
      labelInput.addEventListener("input", function () {
        pcLinkUi.labelDraft = labelInput.value;
      });
      mintRow.appendChild(labelInput);
      mintRow.appendChild(makeButton("pcl-mint", "btn-primary btn-xs", t("pclMintBtn"), async function () {
        const res = await apiFetch("/api/ui/pc-link/pair-code", {
          method: "POST",
          body: { label: pcLinkUi.labelDraft.trim() || "companion-pc" }
        });
        if (res.ok && res.data) {
          pcLinkUi.lastPair = res.data;
          renderPcLinkPanel();
        } else {
          showToast(extractErrMsg(res.data, res.status), "error");
        }
      }));
      card.appendChild(mintRow);
    }

    if (pcLinkUi.lastPair) {
      const minted = el("div", "pcl-minted");
      minted.appendChild(el("p", "pcl-meta", t("pclCodeLabel") + ": " + safeStr(pcLinkUi.lastPair.pair_code)));
      if (pcLinkUi.lastPair.jeobts_uri) {
        minted.appendChild(el("p", "pcl-uri", t("pclUriLabel") + ": " + safeStr(pcLinkUi.lastPair.jeobts_uri)));
      }
      card.appendChild(minted);
    }

    if (pcLinkUi.devices.length === 0) {
      card.appendChild(el("p", "form-hint", t("pclEmpty")));
    } else {
      pcLinkUi.devices.forEach(function (dev) {
        const row = el("div", "pcl-row");
        const top = el("div", "pcl-row-top");
        top.appendChild(el("strong", "", safeStr(dev.label || dev.device_id)));
        top.appendChild(el("span", "badge badge-neutral", safeStr(dev.os_kind || "other")));
        const devState = safeStr(dev.state || "offline");
        top.appendChild(el("span", devState === "online" ? "badge badge-live" : "badge badge-danger", devState));
        row.appendChild(top);

        const perms = dev.permissions || {};
        const summary = [
          t("pclBrowser") + "=" + safeStr(perms.browser || "off"),
          t("pclFolder") + "=" + (perms.share_folder ? "on" : "off"),
          t("pclStatus") + "=" + (perms.show_status ? "on" : "off"),
          t("pclApprove") + "=" + safeStr(perms.approval_channel || "here_only"),
          t("pclAuto") + "=" + (perms.autostart ? "on" : "off")
        ].join(" · ");
        row.appendChild(el("p", "pcl-meta", summary));

        if (state.isOwner && devState !== "revoked") {
          const editor = el("div", "pcl-editor");
          const browserSel = makePclSelect(t("pclBrowser"), ["off", "read_only", "ask_before_act"], safeStr(perms.browser || "off"));
          const approveSel = makePclSelect(t("pclApprove"), ["here_only", "both_here_and_server"], safeStr(perms.approval_channel || "here_only"));
          const folderChk = makePclCheck(t("pclFolder"), perms.share_folder);
          const statusChk = makePclCheck(t("pclStatus"), perms.show_status);
          const autoChk = makePclCheck(t("pclAuto"), perms.autostart);
          editor.appendChild(browserSel.wrap);
          editor.appendChild(approveSel.wrap);
          editor.appendChild(folderChk.wrap);
          editor.appendChild(statusChk.wrap);
          editor.appendChild(autoChk.wrap);
          row.appendChild(editor);

          const actions = el("div", "pcl-actions");
          actions.appendChild(makeButton("pcl-save-" + dev.device_id, "btn-primary btn-xs", t("pclSaveBtn"), async function () {
            const payload = {
              permissions: {
                browser: browserSel.select.value,
                share_folder: folderChk.input.checked,
                show_status: statusChk.input.checked,
                approval_channel: approveSel.select.value,
                autostart: autoChk.input.checked
              }
            };
            const res = await apiFetch("/api/ui/pc-link/devices/" + encodeURIComponent(dev.device_id) + "/permissions", {
              method: "POST",
              body: payload
            });
            if (res.ok) {
              showToast(t("pclSaved"), "success");
              await loadPcLinkData();
            } else {
              showToast(extractErrMsg(res.data, res.status), "error");
            }
          }));
          actions.appendChild(makeButton("pcl-revoke-" + dev.device_id, "btn-danger btn-xs", t("pclRevokeBtn"), async function () {
            const res = await apiFetch("/api/ui/pc-link/devices/" + encodeURIComponent(dev.device_id) + "/revoke", {
              method: "POST",
              body: {}
            });
            if (res.ok) {
              showToast(t("pclRevoked"), "success");
              await loadPcLinkData();
            } else {
              showToast(extractErrMsg(res.data, res.status), "error");
            }
          }));
          row.appendChild(actions);
        }
        card.appendChild(row);
      });
    }

    const jobsCard = el("div", "glass-card pcl-card");
    jobsCard.appendChild(el("h3", "card-title", t("pclJobsTitle")));
    if (pcLinkUi.jobs.length === 0) {
      jobsCard.appendChild(el("p", "form-hint", t("pclJobsEmpty")));
    } else {
      pcLinkUi.jobs.slice(0, 12).forEach(function (job) {
        const jrow = el("div", "pcl-row-top");
        jrow.appendChild(el("strong", "", safeStr(job.action_kind || "job")));
        jrow.appendChild(el("span", "badge badge-neutral", safeStr(job.state || "queued")));
        const hasReceipt = Boolean(job.approval_receipt_sha256);
        jrow.appendChild(el("span", hasReceipt ? "badge badge-live" : "badge badge-neutral", t(hasReceipt ? "pclReceiptYes" : "pclReceiptNo")));
        jrow.appendChild(el("span", "pcl-meta", safeStr(job.device_id || "")));
        jobsCard.appendChild(jrow);
      });
    }

    box.appendChild(card);
    box.appendChild(jobsCard);
  }
