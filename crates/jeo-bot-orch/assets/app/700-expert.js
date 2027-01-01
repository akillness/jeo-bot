  /* --- The pages for experts: skills, memory, screen, JEV --- */
  const SKILL_I18N = {
    en: {
      skillRead: "Read the text of this skill",
      skillReadGone: "The files of this skill are not there any more.",
      skillReadHidden: "This file also has characters that nobody can see. The bot reads them. Approve it only if you know who wrote it.",
      skillReadLong: "This skill is too long to be shown here. Look at its files on this computer before you approve it.",
      skillReadMasked: "A line that looks like a key or a password is not shown whole. The bot reads all of it.",
      skillReadNoText: "This file is not a text, so it is not shown here."
    },
    ko: {
      skillRead: "스킬 내용 읽기",
      skillReadGone: "이 스킬의 파일이 더는 없습니다.",
      skillReadHidden: "이 파일에는 눈에 보이지 않는 글자도 있습니다. 봇은 그 글자도 읽습니다. 누가 썼는지 알 때만 승인하세요.",
      skillReadLong: "너무 길어서 여기에 보여 줄 수 없습니다. 승인하기 전에 이 컴퓨터에서 파일을 직접 확인하세요.",
      skillReadMasked: "키나 비밀번호처럼 보이는 줄은 일부나 전부를 가렸습니다. 봇은 그 줄을 모두 읽습니다.",
      skillReadNoText: "글이 아닌 파일이라 여기에 보여 줄 수 없습니다."
    }
  };
  Object.assign(I18N.en, SKILL_I18N.en);
  Object.assign(I18N.ko, SKILL_I18N.ko);

  /* The parts of a page: `[{ key, sig, build }]`. A part is built again only when it shows something else,
     so the focus and the place stay while live data arrives. */
  function drawParts(box, parts) {
    const open = Array.from(state.expandedHashes);
    reconcileChildren(box, parts, function (part) { return part.key; }, function (part) {
      return JSON.stringify([state.lang, open, part.sig]);
    }, function (part) { return part.build(); });
  }

  /* Nothing to show yet, or what went wrong instead. */
  function nothingPart() {
    const text = evolveTrouble() || t(isEvolveLoading() ? "detLoading" : "evolveEmpty");
    return { key: "none", sig: text, build: function () { return el("div", "empty-state", text); } };
  }

  /* While the server works, the focus is on the card, because its buttons cannot take it. */
  function holdFocus(card, action) {
    card.tabIndex = -1;
    card.setAttribute("data-action", action);
    return card;
  }

  /* Which bot the page is about. It stands on top, because the chat behind it can be another one. */
  function renderBotChoice(pill, action) {
    const page = pill.parentNode;
    let box = page.querySelector(".ev-bot");
    if (!box) {
      box = el("div", "ev-bot");
      page.insertBefore(box, page.firstChild);
    }
    pill.hidden = true;
    const options = botOptions(state.bots.map(function (bot) { return bot.slug; }));
    if (action === "evolve-bot:skills") {
      options.forEach(function (option) {
        const n = waitingSkills().filter(function (skill) { return skill.bot_slug === option[0]; }).length;
        if (n > 0) option[1] += " · " + tf("setWaits", { n: n });
      });
    }
    const chosen = evolveBot();
    reconcileChildren(box, options.length > 0 ? [options] : [], function () { return "bot"; }, function (list) { return JSON.stringify([state.lang, list, chosen]); }, function (list) {
      return makeField(t("evBot"), makeSelect(action, list, chosen, showEvolveOf), "");
    });
  }

  function makeOwnerCheck(key) {
    // Nobody can say yes to a skill on a paired phone.
    if (!state.isOwner) return el("p", "ev-quiet", t("evolveOnComputer"));
    const label = el("label", "checkbox-label");
    const box = el("input");
    box.type = "checkbox";
    nameControl(box, "owner-check:" + key);
    box.checked = Boolean(state.evolveOwnerChecks.get(key));
    box.addEventListener("change", function () { state.evolveOwnerChecks.set(key, box.checked); });
    label.appendChild(box);
    label.appendChild(el("span", "", t("evolveOwnerConfirm")));
    return label;
  }

  /* Another version of the same skill needs a new look, so its old tick is gone. */
  function dropOldChecks(prefix, key) {
    state.evolveOwnerChecks.forEach(function (_value, k) {
      if (k.indexOf(prefix) === 0 && k !== key) state.evolveOwnerChecks.delete(k);
    });
  }

  function decisionPrefix(rec) {
    return "decision:" + safeStr(rec.bot_slug) + ":" + safeStr(rec.name) + ":";
  }

  function restorePrefix(rec) {
    return "restore:" + safeStr(rec.bot_slug) + ":" + safeStr(rec.quarantine_batch_id) + ":";
  }

  /* The texts that were opened, by the key of the tick below them. */
  const skillTexts = new Map();

  /* What a card shows of its text, in short: the same files have the same fingerprint. */
  function textState(prefix, rec) {
    const seen = skillTexts.get(prefix + safeStr(rec.content_sha256));
    return seen && [seen.loading, seen.error, seen.data && seen.data.on_disk_sha256];
  }

  async function loadSkillText(rec, insp, key) {
    const seen = { loading: true, error: "", data: null };
    skillTexts.set(key, seen);
    scheduleRender({ skills: true });
    const res = await apiFetch("/api/ui/evolve/skills/text?bot=" + encodeURIComponent(safeStr(rec.bot_slug)) + "&skill=" + encodeURIComponent(safeStr(rec.name)));
    if (skillTexts.get(key) !== seen) return;
    seen.loading = false;
    if (res.ok) seen.data = res.data;
    else seen.error = extractErrMsg(res.data, res.status);
    scheduleRender({ skills: true });
    if (res.status === 401) showAuthOverlay(t("authErr401"));
    // The card is about other files than these.
    if (res.ok && res.data.on_disk_sha256 !== insp.on_disk_sha256) loadEvolveAgain();
  }

  /* Whether other files stand there now than the ones that were suggested. */
  function isSkillChanged(rec, insp, key) {
    const seen = skillTexts.get(key);
    return [insp.on_disk_sha256, seen && seen.data && seen.data.on_disk_sha256].some(function (sha) {
      return Boolean(sha) && sha !== rec.content_sha256;
    });
  }

  function buildSkillFile(file) {
    const box = el("section", "ev-file");
    box.appendChild(el("h5", "hash-label", safeStr(file.name)));
    if (file.hidden) box.appendChild(el("p", "msg-error", t("skillReadHidden")));
    if (file.masked) box.appendChild(el("p", "ev-quiet", t("skillReadMasked")));
    box.appendChild(file.is_text ? el("div", "ev-file-text", safeStr(file.text)) : el("p", "ev-quiet", t("skillReadNoText")));
    return box;
  }

  /* The whole text, to be read before the tick. Each opening asks for it anew. */
  function buildSkillText(rec, insp, key) {
    const fold = makeFold("skill-text:" + key, el("summary", "page-fold-head", t("skillRead")), "page-fold");
    fold.addEventListener("toggle", function () {
      if (!fold.open) skillTexts.delete(key);
      else if (!skillTexts.has(key)) loadSkillText(rec, insp, key);
    });
    const seen = skillTexts.get(key);
    if (!seen) return fold;
    if (!seen.data) {
      fold.appendChild(el("p", "ev-quiet", seen.loading ? t("detLoading") : seen.error));
      if (!seen.loading) fold.appendChild(makeButton("skill-text-again:" + key, "btn-ghost btn-sm", t("teamRetry"), function () { loadSkillText(rec, insp, key); }));
      return fold;
    }
    const files = Array.isArray(seen.data.files) ? seen.data.files : [];
    if (files.length === 0) {
      fold.appendChild(el("p", "ev-quiet", t(seen.data.too_long ? "skillReadLong" : "skillReadGone")));
      return fold;
    }
    const text = el("div", "ev-text");
    text.tabIndex = 0;
    text.setAttribute("role", "region");
    text.setAttribute("aria-label", t("skillRead") + ": " + safeStr(rec.name));
    files.forEach(function (file) { text.appendChild(buildSkillFile(file)); });
    fold.appendChild(text);
    return fold;
  }

  /* What only experts want to know, closed at first. `words`: [name, key of its explanation]. */
  function makeDetails(key, words, nodes) {
    const fold = makeFold(key, el("summary", "page-fold-head", t("numbers")), "page-fold");
    const body = el("div", "ev-details");
    if (words.length > 0) {
      const row = el("div", "ev-words");
      words.forEach(function (word) { row.appendChild(tipWord(word[0], word[1])); });
      body.appendChild(row);
    }
    nodes.forEach(function (node) { body.appendChild(node); });
    fold.appendChild(body);
    return fold;
  }

  function tipWord(name, tip) {
    return withTip(el("span", "", name), name, tip);
  }

  function makeDetailBlock(name, facts) {
    const block = el("section", "ev-block");
    block.appendChild(el("h4", "", name));
    block.appendChild(makeFacts(facts));
    return block;
  }

  function hashOrNothing(hash) {
    return hash ? makeHashPill(hash, "") : "";
  }

  function headingPart(key) {
    return { key: key, sig: key, build: function () { return el("h3", "section-label", t(key)); } };
  }

  function buildPendingSkill(cardData) {
    const rec = cardData.record || {};
    const insp = cardData.inspection || {};
    const evalRun = cardData.eval || null;
    const checkPrefix = decisionPrefix(rec);
    const checkKey = checkPrefix + safeStr(rec.content_sha256);
    dropOldChecks(checkPrefix, checkKey);

    const card = holdFocus(el("div", "glass-card is-confirm"), "skill-card:" + rec.name);
    const head = el("div", "card-head");
    head.appendChild(el("h4", "card-title", safeStr(rec.name)));
    if (evalRun && typeof evalRun.passed === "boolean") {
      head.appendChild(el("span", "badge " + (evalRun.passed ? "badge-live" : "badge-danger"), t(evalRun.passed ? "evolveEvalPass" : "evolveEvalFail")));
    }
    card.appendChild(head);
    if (rec.description) card.appendChild(el("p", "ev-about", safeStr(rec.description)));
    const wanted = safeStr(rec.confirm_intent);
    const wish = [{ promote_to_active: t("evWantsUse"), permanent_retire: t("evWantsOut") }[wanted] || wanted];
    if (wanted === "permanent_retire") {
      wish.push(tf("evGrace", { n: Number(cardData.quarantine_grace_days_elapsed || 0), max: Number(cardData.quarantine_grace_min_days || 14) }));
    }
    if (wish[0]) card.appendChild(el("p", "ev-wish", wish.join(" · ")));
    const isChanged = isSkillChanged(rec, insp, checkKey);
    if (isChanged) card.appendChild(el("p", "msg-error", t("evolveHashMismatch")));

    const findings = Array.isArray(insp.lint_findings) ? insp.lint_findings : [];
    if (findings.length > 0) {
      card.appendChild(el("div", "hash-label", t("evolveLintFindings") + " (" + findings.length + ")"));
      const ul = el("ul", "lint-list");
      findings.forEach(function (finding) { ul.appendChild(el("li", "", safeStr(finding))); });
      card.appendChild(ul);
    }

    if (state.isOwner) card.appendChild(buildSkillText(rec, insp, checkKey));
    card.appendChild(makeOwnerCheck(checkKey));

    const actions = el("div", "skill-actions");
    const busy = state.evolveBusy.has(checkKey);
    // A yes to use a skill is only for the files that were suggested. One that goes for good may go with whatever is there.
    const approveAllowed = wanted === "permanent_retire"
      ? cardData.can_approve_retire !== false
      : cardData.can_approve_promote !== false && !isChanged;
    [["approve", "evolveApprove", "btn-primary"], ["reject", "evolveReject", "btn-danger"]].forEach(function (spec) {
      actions.appendChild(makeButton("skill-" + spec[0] + ":" + rec.name, spec[2] + " btn-sm", t(spec[1]), function () {
        submitSkillDecision(safeStr(rec.bot_slug), safeStr(rec.name), safeStr(rec.content_sha256), spec[0], checkKey);
      }, busy || (spec[0] === "approve" && !approveAllowed)));
    });
    card.appendChild(actions);
    return card;
  }

  function buildSetAsideSkill(q) {
    const rec = q.record || {};
    const batchId = safeStr(rec.quarantine_batch_id);
    const checkPrefix = restorePrefix(rec);
    const checkKey = checkPrefix + safeStr(rec.content_sha256);
    dropOldChecks(checkPrefix, checkKey);
    const card = holdFocus(el("div", "glass-card"), "skill-aside:" + batchId + ":" + rec.name);
    card.appendChild(el("h4", "card-title", safeStr(rec.name)));
    if (rec.description) card.appendChild(el("p", "ev-about", safeStr(rec.description)));
    const insp = q.inspection || {};
    const isChanged = isSkillChanged(rec, insp, checkKey);
    if (isChanged) card.appendChild(el("p", "msg-error", t("evolveHashMismatch")));
    if (state.isOwner) card.appendChild(buildSkillText(rec, insp, checkKey));
    card.appendChild(makeOwnerCheck(checkKey));
    const actions = el("div", "skill-actions");
    actions.appendChild(makeButton("skill-restore:" + batchId + ":" + rec.name, "btn-primary btn-sm", t("evolveRestore"), function () {
      submitSkillRestore(safeStr(rec.bot_slug), batchId, safeStr(rec.content_sha256), checkKey, safeStr(rec.name));
    }, !batchId || isChanged || state.evolveBusy.has(checkKey)));
    card.appendChild(actions);
    return card;
  }

  /* The skills that the bot uses: what each one is for, and who wrote it. */
  function buildSkillList(skills) {
    const list = el("ul", "ev-list");
    skills.forEach(function (skill) {
      const row = el("li", "ev-row");
      const top = el("div", "ev-row-top");
      top.appendChild(el("strong", "", safeStr(skill.name)));
      top.appendChild(el("span", "ev-quiet", knownText("evFrom_", safeStr(skill.origin))));
      row.appendChild(top);
      if (skill.description) row.appendChild(el("p", "ev-about", safeStr(skill.description)));
      list.appendChild(row);
    });
    return list;
  }

  function signedPercent(bps) {
    return (bps >= 0 ? "+" : "") + (bps / 100).toFixed(1) + "%";
  }

  /* `tests`: what the test of a waiting skill measured, by the name of the skill. */
  function buildSkillDetails(skills, tests) {
    const names = {
      state: t("evolveColState"), from: t("evolveColOrigin"), rev: t("evolveColRev"), score: t("evolveColScore"), sha: t("evolveHashSha"),
      group: t("evGroup"), kept: t("evolveEvalD3"), rating: t("evolveEvalRubric"), compared: t("evolveEvalDelta"), receipt: t("evolveHashReceipt")
    };
    const words = [[names.rev, "evTipVersion"], [names.score, "evTipScore"], [names.sha, "evTipSha"]];
    if (skills.some(function (skill) { return skill.quarantine_batch_id; })) words.push([names.group, "evTipGroup"]);
    if (Object.keys(tests).length > 0) {
      words.push([names.kept, "evTipKept"], [names.rating, "evTipRating"], [names.compared, "evTipCompared"], [names.receipt, "evTipReceipt"]);
    }
    return makeDetails("skill-details", words, skills.map(function (skill) {
      const test = tests[skill.name];
      return makeDetailBlock(safeStr(skill.name), [
        [names.state, knownText("evState_", safeStr(skill.state))],
        [names.from, knownText("evFrom_", safeStr(skill.origin))],
        [names.rev, String(Number(skill.revision || 1))],
        [names.score, (Number(skill.decayed_score_milli || 0) / 1000).toFixed(2)],
        [names.sha, hashOrNothing(skill.content_sha256)],
        [names.group, safeStr(skill.quarantine_batch_id)]
      ].concat(test ? [
        [names.kept, (Number(test.d3_stage2_preserved_bps || 0) / 100).toFixed(1) + "%"],
        [names.rating, (Number(test.rubric_score_bps || 0) / 100).toFixed(1) + "%"],
        [names.compared, signedPercent(Number(test.comparative_delta_bps || 0))],
        [names.receipt, hashOrNothing(test.jev_receipt_sha256)]
      ] : []));
    }));
  }

  function skillBusy(card) {
    const hash = safeStr((card.record || {}).content_sha256);
    return Array.from(state.evolveBusy).some(function (key) { return hash !== "" && key.endsWith(":" + hash); });
  }

  function renderSkillsView() {
    keepFocusIn(byId("view-skills"), drawSkills);
  }

  function drawSkills() {
    renderSkillsV2Panel();
    renderS4bSkillsPanel();
    const ev = evolveShown();
    renderBotChoice(dom.skillsBotPill, "evolve-bot:skills");
    if (!ev || ev.error) {
      drawParts(dom.skillsContent, [nothingPart()]);
      return;
    }
    const skills = ev.skills || {};
    const listOf = function (name) { return Array.isArray(skills[name]) ? skills[name] : []; };
    const pending = listOf("pending_confirm");
    const setAside = listOf("quarantined");
    const all = listOf("all_skills");
    const used = all.filter(function (skill) { return skill.state === "active"; });
    const bot = evolveBot();
    const hasV2 = Array.isArray(saUi.skillsV2) && saUi.skillsV2.some(function (sk) {
      return !bot || !sk.bot_slug || sk.bot_slug === bot;
    });

    const parts = [];
    if (pending.length > 0) parts.push(headingPart("evolvePending"));
    pending.forEach(function (card) {
      const rec = card.record || {};
      parts.push({ key: "waits:" + rec.bot_slug + ":" + rec.name, sig: [card, skillBusy(card), textState(decisionPrefix(rec), rec)], build: function () { return buildPendingSkill(card); } });
    });
    if (used.length > 0) {
      parts.push(headingPart("evHeadUse"));
      parts.push({ key: "used", sig: used.map(function (skill) { return [skill.name, skill.description, skill.origin]; }), build: function () { return buildSkillList(used); } });
    } else if (!hasV2 || pending.length + setAside.length > 0) {
      const none = pending.length + setAside.length === 0 ? "evolveNoSkills" : "evNoneUsed";
      parts.push({ key: "none", sig: none, build: function () { return el("div", "empty-state", t(none)); } });
    }
    if (setAside.length > 0) parts.push(headingPart("evolveQuarantined"));
    setAside.forEach(function (card) {
      const rec = card.record || {};
      parts.push({ key: "aside:" + rec.quarantine_batch_id + ":" + rec.name, sig: [card, skillBusy(card), textState(restorePrefix(rec), rec)], build: function () { return buildSetAsideSkill(card); } });
    });
    if (all.length > 0) {
      const tests = {};
      pending.forEach(function (card) { if (card.eval) tests[(card.record || {}).name] = card.eval; });
      parts.push({ key: "all", sig: [all, tests], build: function () { return buildSkillDetails(all, tests); } });
    }
    drawParts(dom.skillsContent, parts);
  }

  /* The state that this one went back to: its number, or 0. The program names such a state itself. */
  function wentBackTo(snap) {
    const back = /^rollback-to-v(\d+)-[0-9a-f]+$/.exec(safeStr(snap.label));
    return back ? Number(back[1]) : 0;
  }

  /* The name of the saved state with this number. One that went back has the name of the other one. */
  function stateNamed(version, snaps) {
    const snap = snaps.find(function (one) { return Number(one.version) === version; });
    const back = snap ? wentBackTo(snap) : 0;
    if (back > 0 && back < version) return stateNamed(back, snaps);
    const label = safeStr(snap && snap.label);
    return label === "v1-bootstrap" ? t("evStateStart") : label || tf("evStateNumber", { n: version });
  }

  function stateName(snap, snaps) {
    const name = stateNamed(Number(snap.version), snaps);
    return wentBackTo(snap) > 0 ? tf("evStateBack", { name: name }) : name;
  }

  function buildSnapshotRow(s, snaps, targetBot) {
    const ver = Number(s.version);
    const rKey = "rollback:" + targetBot + ":" + ver;
    const confirming = state.pendingRollbackConfirmKey === rKey;

    const row = el("div", "ev-row");
    const top = el("div", "ev-row-top");
    const name = el("div", "ev-state-name");
    name.appendChild(el("strong", "", stateName(s, snaps)));
    name.appendChild(el("span", "ev-quiet", chatTime(s.created_at)));
    top.appendChild(name);
    if (!confirming) {
      top.appendChild(makeButton("rollback:" + rKey, "btn-ghost btn-sm", t("evolveRollback"), function () {
        state.pendingRollbackConfirmKey = rKey;
        renderOntologyView();
        focusAction("rollback-keep:" + rKey, true);
      }, state.evolveBusy.has(rKey)));
    }
    row.appendChild(top);

    if (confirming) {
      const confirmBox = el("div", "rollback-confirm-box");
      confirmBox.appendChild(el("span", "", tf("evolveRollbackPrompt", { name: stateNamed(ver, snaps) })));
      const cActions = el("div", "rollback-confirm-actions");
      cActions.appendChild(makeButton("rollback-do:" + rKey, "btn-danger btn-sm", t("evRollbackDo"), function () {
        submitOntologyRollback(targetBot, ver, rKey, stateNamed(ver, snaps));
      }, state.evolveBusy.has(rKey)));
      cActions.appendChild(makeButton("rollback-keep:" + rKey, "btn-ghost btn-sm", t("cancel"), function () {
        state.pendingRollbackConfirmKey = null;
        renderOntologyView();
      }));
      confirmBox.appendChild(cActions);
      row.appendChild(confirmBox);
    }
    return row;
  }

  /* The same kind of problem is said once, with its number. An unknown one is shown as it is. */
  function buildViolations(violations) {
    const card = el("div", "glass-card is-deny");
    card.appendChild(el("h3", "card-title", t("evolveViolations")));
    const list = el("ul", "lint-list");
    const said = violations.map(function (violation) {
      const key = "evOdd_" + safeStr(violation.kind);
      return I18N.en[key] ? t(key) : safeStr(violation.kind) + ": " + safeStr(violation.detail);
    });
    unique(said).forEach(function (text) {
      const n = said.filter(function (other) { return other === text; }).length;
      list.appendChild(el("li", "", n > 1 ? tf("evOddMany", { text: text, n: n }) : text));
    });
    card.appendChild(list);
    return card;
  }

  /* What the bot has noted, and whether something looks odd. */
  function buildMemoryState(drift, isOdd, full) {
    const card = el("div", "glass-card");
    const isEmpty = Number(drift.entities || 0) === 0;
    if (isEmpty) card.appendChild(el("p", "ev-about", t("evMemoryEmpty")));
    else {
      const counts = makeFacts([
        [tipWord(t("evThings"), "evTipThings"), Number(drift.entities).toLocaleString()],
        [tipWord(t("evLinks"), "evTipLinks"), Number(drift.relations || 0).toLocaleString()]
      ]);
      counts.className += " ev-counts";
      card.appendChild(counts);
    }
    if (!isOdd && !isEmpty) card.appendChild(toneLine(["ok", t("evMemoryFine")]));
    if (full >= 80) card.appendChild(toneLine(["warn", tf("evMemoryFull", { p: Math.round(full) })]));
    return card;
  }

  function buildMemoryDetails(drift, storage, violations, snaps) {
    const names = { drift: t("evolveDrift"), types: t("evolveTypes"), links: t("evolvePredicates"), verdict: t("evVerdict"), sha: t("evolveHashSha") };
    const more = Number(drift.candidate_types || 0) > 0 ? " · " + tf("evolveCandidates", { n: Number(drift.candidate_types) }) : "";
    const size = formatBytes(storage.total_bytes) + " / " + formatBytes(storage.max_bytes || 268435456) + " (" + Number(storage.usage_percent || 0).toFixed(1) + "%)";
    const nodes = [makeFacts([
      [tipWord(names.types, "evTipTypes"), Number(drift.active_types || 0) + more],
      [tipWord(names.links, "evTipPredicates"), String(Number(drift.active_predicates || 0))],
      [tipWord(names.drift, "evTipDrift"), Number(drift.drift_score || 0).toFixed(3) + " · " + t("evolveDriftThreshold") + " " + Number(drift.drift_threshold || 0.25).toFixed(2)],
      [tipWord(t("evolveKgSize"), "evTipSize"), size]
    ])];
    if (violations.length > 0) {
      const list = el("ul", "ev-raw");
      violations.forEach(function (violation) { list.appendChild(el("li", "", safeStr(violation.kind) + ": " + safeStr(violation.detail))); });
      nodes.push(list);
    }
    if (snaps.length > 0) {
      const words = el("div", "ev-words");
      words.appendChild(tipWord(names.verdict, "evTipVerdict"));
      words.appendChild(tipWord(names.sha, "evTipSha"));
      nodes.push(words);
    }
    snaps.forEach(function (snap) {
      nodes.push(makeDetailBlock(stateName(snap, snaps) + " (v" + Number(snap.version) + ")", [
        [names.types, snap.type_count === undefined ? "" : String(snap.type_count)],
        [names.links, snap.predicate_count === undefined ? "" : String(snap.predicate_count)],
        [names.drift, Number(snap.drift_score || 0).toFixed(3)],
        [names.verdict, snap.conservative_verdict ? knownText("evVerdict_", safeStr(snap.conservative_verdict)) : ""],
        [names.sha, hashOrNothing(snap.schema_hash)]
      ]));
    });
    return makeDetails("memory-details", [], nodes);
  }

  function buildSnapshots(snaps, targetBot) {
    const card = holdFocus(el("div", "glass-card"), "snapshots");
    card.appendChild(el("h3", "card-title", t("evolveSnapshots")));
    const list = el("div", "ev-list");
    snaps.forEach(function (snap) { list.appendChild(buildSnapshotRow(snap, snaps, targetBot)); });
    card.appendChild(list);
    return card;
  }

  function renderOntologyView() {
    // Taking the question back leads to the button that asked it.
    const action = safeStr(document.activeElement && document.activeElement.getAttribute("data-action")).replace(/^rollback-(keep|do):/, "rollback:");
    keepFocusIn(byId("view-ontology"), function () {
      drawMemory();
      if (/^rollback:/.test(action)) focusAction(action);
    });
  }

  function drawMemory() {
    const ev = evolveShown();
    renderBotChoice(dom.ontologyBotPill, "evolve-bot:memory");
    const drift = (ev && !ev.error && ev.ontology && ev.ontology.drift) || {};
    const halted = drift.drift_halted ? t("evolveDriftHalted") : "";
    dom.ontologyDriftBanner.hidden = halted === "";
    if (dom.ontologyDriftBanner.textContent !== halted) dom.ontologyDriftBanner.textContent = halted;
    if (!ev || ev.error) {
      drawParts(dom.ontologyContent, [nothingPart()]);
      return;
    }
    const storage = (ev.ontology && ev.ontology.kg_storage) || {};
    const violations = Array.isArray(drift.violations) ? drift.violations : [];
    const snaps = Array.isArray(drift.snapshots) ? drift.snapshots : [];
    const targetBot = safeStr(ev.bot || state.selectedBot);
    const full = Number(storage.usage_percent || 0);
    const isOdd = violations.length > 0 || Boolean(drift.drift_halted);
    const parts = [{ key: "state", sig: [drift.entities, drift.relations, isOdd, full >= 80 ? Math.round(full) : 0], build: function () { return buildMemoryState(drift, isOdd, full); } }];
    if (violations.length > 0) parts.push({ key: "problems", sig: violations, build: function () { return buildViolations(violations); } });
    if (snaps.length > 0) parts.push({ key: "snapshots", sig: [snaps, targetBot, state.pendingRollbackConfirmKey, Array.from(state.evolveBusy)], build: function () { return buildSnapshots(snaps, targetBot); } });
    parts.push({ key: "numbers", sig: [drift, storage], build: function () { return buildMemoryDetails(drift, storage, violations, snaps); } });
    drawParts(dom.ontologyContent, parts);
    renderS4aIntelPanel();
  }

  function jevModeName(mode) {
    return { off: t("setOff"), shadow: t("setShadow"), advisory: t("setAdvisory"), enforce: t("setEnforce") }[mode] || mode;
  }

  /* What JEV is asked can have a mode of its own in the settings file: [what, mode], where it differs. */
  function jevExceptions(jev) {
    const own = jev.op_modes && typeof jev.op_modes === "object" ? jev.op_modes : {};
    return Object.keys(own).filter(function (name) { return own[name] !== jev.mode; }).map(function (name) { return [name, own[name]]; });
  }

  /* The words of the settings file for what JEV is asked. One the page does not know stays as it is. */
  function jevAskName(name) {
    const key = "jevAsk_" + name.replace(/-/g, "_");
    return I18N.en[key] ? t(key) : name;
  }

  /* `mode` is empty as long as nobody knows it, also when the settings file cannot be read (`trouble`).
     `teamMode`: how the team asks JEV, empty when it does not. */
  function buildJevMode(mode, exceptions, trouble, teamMode) {
    const card = holdFocus(el("div", "glass-card jev-mode-card"), "jev-mode");
    const seg = el("div", "jev-mode-segmented");
    seg.setAttribute("role", "group");
    seg.setAttribute("aria-label", t("jevModeCardTitle"));
    JEV_MODES.forEach(function (name) {
      const active = mode === name;
      const btn = makeButton("jev-mode:" + name, "", jevModeName(name), function () { setJevMode(name); }, state.jevModeBusy);
      btn.className = "jev-mode-btn" + (active ? " is-active" : "");
      btn.setAttribute("data-jev-mode", name);
      btn.setAttribute("aria-pressed", active ? "true" : "false");
      seg.appendChild(btn);
    });
    const head = el("div", "field-name");
    head.appendChild(el("h3", "card-title", t("jevModeCardTitle")));
    head.appendChild(explain(seg, t("jevModeCardTitle"), "jevModeCardSubtitle"));
    card.appendChild(head);
    card.appendChild(seg);
    const means = { off: "jevIsOff", shadow: "jevIsShadow", advisory: "jevIsAdvisory", enforce: "jevIsEnforce" }[mode];
    if (means) card.appendChild(el("p", "jev-mode-means", t(means)));
    if (trouble) {
      card.appendChild(el("p", "jev-mode-means", t("jevUnread")));
      card.appendChild(el("p", "form-hint", trouble));
    }
    if (exceptions.length > 0) {
      card.appendChild(el("p", "jev-mode-means", t("jevExcept")));
      card.appendChild(makeFacts(exceptions.map(function (own) { return [jevAskName(own[0]), jevModeName(own[1])]; })));
    }
    if (teamMode) card.appendChild(el("p", "jev-mode-means", tf("teamJevElsewhere", { mode: jevModeName(teamMode) })));
    return card;
  }

  /* One thing that happened: what, how it ended, when, and quiet words below. */
  function buildEventRow(what, word, tone, at, under, hash) {
    const row = el("li", "ev-row");
    const top = el("div", "ev-row-top");
    top.appendChild(el("strong", "", what));
    if (word) top.appendChild(el("span", "badge " + tone, word));
    row.appendChild(top);
    const line = under.concat(chatTime(at)).filter(Boolean).join(" · ");
    if (line) row.appendChild(el("p", "ev-quiet", line));
    if (hash) row.appendChild(makeHashPill(hash, ""));
    return row;
  }

  function buildEventList(name, tip, empty, rows) {
    const box = el("section", "ev-block");
    const title = el("h4", "", name);
    box.appendChild(tip && rows.length > 0 ? withTip(title, name, tip) : title);
    if (rows.length === 0) box.appendChild(el("p", "ev-quiet", empty));
    else {
      const list = el("ul", "ev-list");
      rows.forEach(function (row) { list.appendChild(row); });
      box.appendChild(list);
    }
    return box;
  }

  const JEV_TONES = { permit: "badge-live", pass: "badge-live", needs_confirm: "badge-confirm", needswork: "badge-confirm", reject: "badge-danger", fail: "badge-danger" };

  /* Only these questions end with yes, no or "ask you first". The program notes such a word for every one. */
  const JEV_GATES = ["review", "gate-tool", "decide-action", "moderate"];
  function jevSaid(op, verdict) {
    const isGateWord = ["permit", "proposal_only", "needs_confirm", "reject"].indexOf(verdict) >= 0;
    return isGateWord && JEV_GATES.indexOf(op) < 0 ? "" : verdict;
  }

  /* An answer of JEV: what it was asked, what it said, who said it and how long that took. */
  function buildJevAnswer(op, answer, at) {
    const said = jevSaid(safeStr(op), safeStr(answer.verdict));
    return buildEventRow(jevAskName(safeStr(op)), knownText("evSaid_", said), JEV_TONES[said] || "badge-neutral", at, [
      knownText("evWho_", safeStr(answer.backend || "offline_fallback")),
      answer.latency_ms ? Number(answer.latency_ms) + " ms" : "",
      answer.lane ? knownText("evLane_", safeStr(answer.lane)) : ""
    ], answer.receipt_sha256);
  }

  function buildJevFacts(jev) {
    const rtk = jev.rtk || {};
    const p2 = jev.p2_eval || {};
    return makeFacts([
      [t("evAddress"), safeStr(jev.qev_gateway_url)],
      [tipWord(t("evolveRtkSaved"), "evTipRtk"), formatBytes(rtk.total_omitted_bytes) + " · " + tf("evSaved", {
        k: Number(rtk.estimated_tokens_saved || 0).toLocaleString(), p: Number(rtk.savings_percent || 0), n: Number(rtk.total_runs || 0)
      })],
      [t("evolveBulkhead"), t(jev.bulkhead_in_flight ? "evolveBulkheadBusy" : "evolveBulkheadIdle") + " (" + Number(jev.bulkhead_in_flight_count || 0) + "/" + Number(jev.bulkhead_max_in_flight || 1) + ") · " + t("evolveBulkheadQueue") + ": " + Number(jev.bulkhead_high_waiters || 0) + " · shed: " + Number(jev.shed_count || 0) + " · off: " + Number(jev.unreachable_count || 0)],
      [tipWord(t("evolveCache"), "evTipCache"), String(Number(jev.cache_entries || 0))],
      [tipWord(t("evolveP2Eval"), "evTipP2"), [
        t("evolveP2Ok") + ": " + Number(p2.completed || 0), t("evolveP2Yield") + ": " + Number(p2.yielded_busy || 0), t("evolveP2Def") + ": " + Number(p2.deferred || 0)
      ].join(" · ")]
    ]);
  }

  function buildBreakers(breakers) {
    return buildEventList(t("evolveBreakers"), "", t("evolveNoBreakers"), breakers.map(function (breaker) {
      const how = safeStr(breaker.state || "closed");
      const errors = Number(breaker.consecutive_failures || 0);
      return buildEventRow(knownText("evWho_", safeStr(breaker.backend)), knownText("evLink_", how), how === "closed" ? "badge-live" : "badge-confirm", "", [errors > 0 ? tf("evErrors", { n: errors }) : ""], "");
    }));
  }

  /* The receipt of an answer knows what it said about the work itself. */
  function buildDecisions(decisions, receipts) {
    return buildEventList(t("evolveRecentDecisions"), "", t("evolveNoDecisions"), decisions.slice(0, 10).map(function (d) {
      const receipt = d.receipt_sha256 ? receipts.find(function (r) { return r.detail && r.detail.receipt_sha256 === d.receipt_sha256; }) : null;
      return buildJevAnswer(d.op || "jev", receipt ? Object.assign({}, d, { verdict: receipt.detail.verdict }) : d, d.created_at);
    }));
  }

  function buildReceipts(receipts) {
    const box = buildEventList(t("evolveReceipts"), "evTipReceipt", t("evolveNoReceipts"), receipts.slice(0, 10).map(function (r) {
      return buildJevAnswer(r.action, r.detail || {}, r.created_at);
    }));
    box.appendChild(el("p", "ev-quiet", t("evolveRattleNote")));
    return box;
  }

  /* The mode on top. Everything that is measured is in one fold below it. */
  function renderJevView(ev) {
    const jev = (ev && ev.jev) ? ev.jev : {};
    const trouble = safeStr(jev.config_error);
    const mode = trouble ? "" : safeStr(jev.mode);
    const exceptions = trouble ? [] : jevExceptions(jev);
    const usable = Boolean(ev) && !ev.error;
    // The team does not follow this page, so "JEV is not asked" alone would be wrong.
    const cfg = teamUi.base;
    const teamMode = !trouble && cfg && cfg.enabled && isJevInTeam(cfg) ? cfg.jev_mode : "";
    const parts = [{ key: "mode", sig: [mode, exceptions, trouble, state.jevModeBusy, teamMode], build: function () { return buildJevMode(mode, exceptions, trouble, teamMode); } }];
    if (usable) {
      parts.push({ key: "numbers", sig: "", build: function () {
        const fold = makeFold("jev-numbers", el("summary", "page-fold-head", t("numbers")), "page-fold");
        fold.appendChild(el("div", "ev-details jev-numbers"));
        return fold;
      } });
    } else {
      parts.push(nothingPart());
    }
    drawParts(dom.jevContent, parts);
    if (!usable) return;
    const listOf = function (name) { return Array.isArray(jev[name]) ? jev[name] : []; };
    drawParts(dom.jevContent.querySelector(".jev-numbers"), [
      { key: "facts", sig: [jev.qev_gateway_url, jev.rtk, jev.p2_eval, jev.bulkhead_in_flight, jev.bulkhead_high_waiters, jev.cache_entries], build: function () { return buildJevFacts(jev); } },
      { key: "breakers", sig: listOf("breakers"), build: function () { return buildBreakers(listOf("breakers")); } },
      { key: "decisions", sig: [listOf("recent_decisions"), listOf("receipt_entries")], build: function () { return buildDecisions(listOf("recent_decisions"), listOf("receipt_entries")); } },
      { key: "receipts", sig: listOf("receipt_entries"), build: function () { return buildReceipts(listOf("receipt_entries")); } }
    ]);
  }

  function buildScreenState(enabled, cua) {
    const card = el("div", "glass-card" + (enabled ? " is-hero-ok" : ""));
    const row = el("div", "cua-hero-left");
    const shieldBox = el("div", "cua-shield-box" + (enabled ? " is-enabled" : ""));
    shieldBox.appendChild(makeSvgIcon("shield", ""));
    row.appendChild(shieldBox);
    const info = el("div", "");
    info.appendChild(el("p", "cua-hero-desc", t(enabled ? "evolveCuaEnabledDesc" : "evolveCuaDisabledDesc")));
    const drv = cua || {};
    const line = el("div", "sa-driver-line");
    const drvName = safeStr(drv.driver_name || "BrowserCdpDriver");
    const drvBin = safeStr(drv.driver_binary);
    line.appendChild(el("span", drv.driver_available ? "badge badge-live" : "badge badge-neutral", drv.driver_available ? (t("saDriverOn") + " · " + drvName + (drvBin ? " (" + drvBin + ")" : "")) : t("saDriverOff")));
    const guards = Array.isArray(drv.policy_guardrails) ? drv.policy_guardrails : [];
    if (guards.length > 0) line.appendChild(el("span", "ev-quiet", t("saDriverGuards") + ": " + guards.join(" · ")));
    info.appendChild(line);
    row.appendChild(info);
    card.appendChild(row);
    return card;
  }

  /* Why a step was stopped. The stage says enough; the words of the program are in the details. */
  function stopWhy(entry) {
    if (entry.needs_confirm) return t("evWhyAsk");
    const stage = safeStr(entry.stage);
    const reason = safeStr(entry.reason);
    if (stage === "tool_gate" && reason.indexOf("allowed_actions") >= 0) return t("evWhyNotListed");
    if (stage === "tool_gate" && reason.indexOf("rate budget") >= 0) return t("evWhyTooFast");
    return I18N.en["evWhy_" + stage] ? t("evWhy_" + stage) : reason || stage;
  }

  /* While screen control is off, the page says so above them, and not once more at each step. */
  function buildStops(entries, enabled) {
    const list = el("ul", "ev-list");
    entries.slice(0, 5).forEach(function (entry) {
      const row = el("li", "ev-row");
      const top = el("div", "ev-row-top");
      top.appendChild(el("strong", "", knownText("evDid_", safeStr(entry.action))));
      top.appendChild(el("span", "ev-quiet", chatTime(entry.created_at)));
      row.appendChild(top);
      if (enabled || entry.stage !== "opt_in") row.appendChild(el("p", "ev-about", stopWhy(entry)));
      list.appendChild(row);
    });
    return list;
  }

  function buildScreenDetails(cua, entries) {
    const measured = cua.receipt_coverage_pct !== null && cua.receipt_coverage_pct !== undefined;
    const nodes = [makeFacts([
      [tipWord(t("evolveCuaLimits"), "evTipLimits"), tf("evCuaLimits", { a: Number(cua.max_actions_per_min || 0), s: Number(cua.max_steps || 0), r: Number(cua.max_repeats || 0) })],
      [t("evolveCuaAllowed"), String(Number(cua.allowed_count || 0))],
      [t("evolveCuaDenied"), String(Number(cua.denied_count || 0))],
      [t("evolveCuaConfirm"), String(Number(cua.needs_confirm_count || 0))],
      [tipWord(t("evolveCuaCoverage"), "evTipReceipt"), tf("stOf", { a: Number(cua.receipt_count || 0), n: Number(cua.evaluated_count || 0) }) + (measured ? " (" + Number(cua.receipt_coverage_pct) + "%)" : "")]
    ])];
    entries.slice(0, 15).forEach(function (entry) {
      nodes.push(makeDetailBlock(safeStr(entry.action) + " · " + chatTime(entry.created_at), [
        [t("evStage"), safeStr(entry.stage)],
        [t("evTier"), safeStr(entry.tier)],
        [t("evReason"), safeStr(entry.reason)],
        [t("evolveHashReceipt"), hashOrNothing(entry.receipt_sha256)]
      ]));
    });
    return makeDetails("screen-details", entries.length > 0 ? [[t("evStage"), "evTipStage"], [t("evTier"), "evTipTier"]] : [], nodes);
  }

  function renderCuaView() {
    const ev = evolveShown();
    renderBotChoice(dom.cuaStatusBadge, "evolve-bot:screen");
    if (!ev || ev.error) {
      drawParts(dom.cuaContent, [nothingPart()]);
      return;
    }
    const cua = ev.cua || {};
    const entries = Array.isArray(cua.recent_denials) ? cua.recent_denials : [];
    const enabled = Boolean(cua.enabled);
    const parts = [{ key: "state", sig: [enabled, cua.driver_available, cua.driver_binary], build: function () { return buildScreenState(enabled, cua); } }];
    if (entries.length > 0) {
      parts.push(headingPart("evolveDenials"));
      parts.push({ key: "stops", sig: [enabled, entries.slice(0, 5)], build: function () { return buildStops(entries, enabled); } });
    }
    parts.push({ key: "numbers", sig: Object.assign({}, cua, { recent_receipts: 0 }), build: function () { return buildScreenDetails(cua, entries); } });
    drawParts(dom.cuaContent, parts);
  }

  PAGES.skills = {
    size: "page", node: "view-skills", tip: "tipSkills", marks: ["skills", "sidebar"], looks: /^evolve-bot:/,
    title: function () { return t("pageSkills"); },
    open: openSkills,
    draw: function () { renderSkillsView(); keepPickFresh(); }
  };

  PAGES.memory = {
    size: "page", node: "view-ontology", tip: "tipMemory", marks: ["ontology", "sidebar"], looks: /^evolve-bot:/,
    title: function () { return t("pageMemory"); },
    open: openEvolve,
    draw: function () { renderOntologyView(); keepPickFresh(); }
  };

  PAGES.screen = {
    size: "page", node: "view-cua", tip: "tipScreen", marks: ["cua", "sidebar"], looks: /^evolve-bot:/,
    title: function () { return t("pageScreen"); },
    open: openEvolve,
    draw: function () { renderCuaView(); keepPickFresh(); }
  };

  PAGES.jev = {
    size: "page", node: "view-jev", tip: "tipJev", marks: ["jev", "team"], looks: true,
    title: function () { return t("pageJev"); },
    open: function () { loadEvolveOverview(); },
    draw: function () { renderJevView(state.evolve); }
  };
