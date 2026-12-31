  /* --- Runs --- */
  const OPEN_RUN_STATES = ["planning", "awaiting_approval", "running", "synthesizing"];
  // Parts still ahead. One that needs an OK shows its whole request in the question itself.
  const TEAM_OPEN_ITEMS = ["waiting", "queued", "running", "needs_owner"];
  // Which existing status color a run or item state borrows.
  const TEAM_PILL = {
    planning: "running", awaiting_approval: "needs_confirm", synthesizing: "running", partial: "queued",
    waiting: "queued", skipped: "cancelled", needs_owner: "needs_confirm"
  };

  function makeTeamPill(key, value) {
    const tone = TEAM_PILL[value] || value;
    const pill = el("span", "status-pill status-" + tone);
    if (tone === "running") {
      const spin = el("span", "spinner");
      spin.setAttribute("aria-hidden", "true");
      pill.appendChild(spin);
    }
    const known = TEAM_I18N.en[key + "_" + value];
    pill.appendChild(document.createTextNode(known ? t(key + "_" + value) : safeStr(value)));
    return pill;
  }

  function isRunOpen(run) {
    return OPEN_RUN_STATES.indexOf(run.state) >= 0;
  }

  /* Tasks the coordinator created. They belong to a run card, not to a bot's own chat. */
  function isTeamTask(task) {
    return Boolean(task && task.execution_options && task.execution_options.delegation);
  }

  /* The newest work on page "team": a row for each. What waits for an answer is the whole card. */
  function renderTeamRuns(mine) {
    byId("team-runs-title").textContent = t("teamRuns");
    const runs = teamRunList();
    const box = byId("team-runs");
    const empty = byId("team-runs-empty");
    empty.hidden = runs.length > 0;
    empty.textContent = t("teamRunsEmpty");
    const more = byId("team-runs-more");
    // Open work, and what the owner just acted on, is never left out.
    const shown = runs.filter(function (run, at) {
      return at < TEAM_RUNS_SHOWN || isRunOpen(run) || teamUi.open.has("acted:" + run.id);
    });
    more.hidden = shown.length === runs.length;
    more.textContent = t("teamRunsMore");
    if (!mine && isTeamHeld(box)) { state.dirty.team = true; return; }
    shown.filter(runWaits).forEach(function (run) { askWholeRun(run.id, run); });
    keepRunFocus(box, function () {
      reconcileChildren(box, shown, function (run) { return "run:" + run.id; }, function (run) {
        return runWaits(run) ? runSig(run, "team") : workSig(run);
      }, function (run) {
        return runWaits(run) ? buildRunCard(run, "team") : buildWorkRow(run);
      });
    });
  }

  /* A row turns into a card when it waits, and back. What had the focus is gone, so its work takes it. */
  function keepRunFocus(box, draw) {
    const active = document.activeElement;
    const entry = active && box.contains(active) ? active.closest("[data-node-key]") : null;
    draw();
    if (!entry || box.contains(document.activeElement)) return;
    const key = entry.getAttribute("data-node-key");
    focusAction(key.replace("run:", "run-open:"));
    focusAction(key);
  }

  /* The word for how it stands: a clean end is not worth one. */
  function runWord(run) {
    if (run.state === "done") return run.partial ? "partial" : "";
    return runWaits(run) ? "awaiting_approval" : run.state;
  }

  function runParts(run) {
    const done = run.items.filter(function (item) { return item.state === "done"; }).length;
    return run.items.length > 0 ? tf("teamRunParts", { done: done, all: run.items.length }) : "";
  }

  function runBots(run) {
    return unique(run.items.map(function (item) { return item.worker_slug; }));
  }

  function workSig(run) {
    const bots = [run.host_slug].concat(runBots(run)).map(function (slug) {
      const bot = findBot(slug) || {};
      return [slug, bot.name, bot.avatar];
    });
    return JSON.stringify([state.lang, truncate(run.request, 160), runParts(run), runWord(run), rowTime(run.created_at), run.dry_run, bots]);
  }

  /* One line of work: who did it, what it was, how far it is. A tap shows all of it. */
  function buildWorkRow(run) {
    const row = makeButton("run-open:" + run.id, "", "", function () { openPopup("run", run.id); });
    row.className = "link-row work-row";
    const bots = runBots(run);
    row.appendChild(makeRowFace({ kind: "room", faces: bots.length > 0 ? bots : [run.host_slug] }));
    const main = el("span", "work-main");
    main.appendChild(el("span", "work-title", truncate(run.request, 160)));
    const under = el("span", "work-under");
    const word = runWord(run);
    if (word) under.appendChild(makeTeamPill("teamRun", word));
    [run.dry_run ? t("teamDry") : "", runParts(run), rowTime(run.created_at)].filter(Boolean).forEach(function (text) {
      under.appendChild(el("span", "work-word", text));
    });
    main.appendChild(under);
    row.appendChild(main);
    row.appendChild(makeSvgIcon("next", "is-sm"));
    return row;
  }

  /* The host's own question while it writes the plan or the final answer, if it has one. */
  function hostQuestion(run) {
    const id = { planning: run.plan_task_id, synthesizing: run.synthesis_task_id }[run.state];
    const task = id ? state.tasksById.get(id) : null;
    return task && task.state === "needs_confirm" ? task : null;
  }

  function runWaits(run) {
    return run.state === "awaiting_approval" || Boolean(hostQuestion(run)) || (isRunOpen(run) && run.items.some(function (item) {
      return item.state === "needs_owner" || item.state === "needs_confirm";
    }));
  }

  /* The bots that were on the team when the run started, or are now when the list left that out. */
  function runRoster(run) {
    const cfg = run.config || teamConfig();
    return cfg ? cfg.workers.map(function (w) { return w.slug; }) : [];
  }

  function runSig(run, where) {
    const ids = run.items.map(function (item) { return item.task_id; }).concat(run.plan_task_id, run.synthesis_task_id);
    const tasks = ids.map(function (id) {
      const task = id ? state.tasksById.get(id) : null;
      return task ? [task.state, state.pendingConfirm.has(task.id), state.pendingCancel.has(task.id)] : null;
    });
    const busy = Array.from(teamUi.busy).filter(function (key) { return key.indexOf(run.id) === 0; });
    // The bots on the card, and those that can be chosen as the better one.
    const slugs = [run.host_slug].concat(run.items.map(function (item) { return item.worker_slug; }), runRoster(run));
    const faces = slugs.map(function (slug) {
      const bot = slug ? findBot(slug) : null;
      return bot ? [slug, bot.name, bot.avatar] : slug;
    });
    return JSON.stringify([state.lang, where, run, tasks, busy, faces, teamUi.cancelAsk === run.id, run.cut ? wholeState(run) : "", isCheckingOn(), isJevSetUp()]);
  }

  /* The list cuts long texts. Whether the whole ones are on their way: "asked", "lost" or "". */
  function wholeState(run) {
    if (teamUi.lost.has(run.id)) return "lost " + teamUi.lost.get(run.id);
    return teamUi.asked.get(run.id) === runStep(run) ? "asked" : "";
  }

  function unique(list) {
    return list.filter(function (value, at) { return value && list.indexOf(value) === at; });
  }

  /* Does JEV check a finished part now? Nobody knows it before the data of JEV is there. */
  function isCheckingOn() {
    const jev = (state.evolve && !state.evolve.error && state.evolve.jev) || {};
    const mode = safeStr((jev.op_modes || {})["evaluate-run"] || jev.mode);
    return !jev.config_error && mode !== "" && mode !== "off";
  }

  /* What is said about the check of a part: "holds", "does_not_hold", "unverified", or "" for nothing.
     The server keeps "unverified" also where nobody wanted a check. */
  function checkOf(run, item) {
    const found = run.dry_run ? "" : safeStr(item.acceptance);
    return found === "unverified" && !isCheckingOn() ? "" : found;
  }

  /* What decided, in short: [name, value]. */
  function runFacts(run) {
    const routes = run.items.map(function (item) { return item.route; }).filter(Boolean);
    if (routes.length === 0) return [];
    const jevs = routes.map(function (route) { return route.jev; }).filter(Boolean);
    const sure = jevs.filter(function (jev) { return jev.note !== "unavailable"; }).map(function (jev) { return Number(jev.p) || 0; });
    if (run.gate && typeof run.gate.parts === "number") sure.push(run.gate.parts);
    const quiet = isJevSetUp() ? t(jevs.length > 0 ? "teamStepNoAnswer" : "teamStepNotAsked") : "";
    const rules = unique(routes.map(function (route) { return route.rule; }));
    const groups = unique(routes.map(function (route) { return route.pool; })).filter(function (pool) {
      return pool !== "team" && pool !== "host" && pool.charAt(0) !== "@";
    });
    return [
      [t("teamStepJev"), sure.length > 0 ? tf("teamStepSure", { p: asPercent(Math.max.apply(null, sure)) }) : quiet],
      [t("teamStepRule"), rules.join(", ") || t("teamStepNone")],
      [t("teamStepGroup"), groups.join(", ") || t("teamStepWhole")]
    ];
  }

  /* Work that was not cut into parts: what was asked is not said once more at its only part. */
  function isWholeRequest(run, item) {
    const flat = function (text) { return safeStr(text).replace(/\s+/g, " ").trim(); };
    const title = flat(item.title).replace(/\s*(\u2026|\.\.\.)$/, "");
    return run.items.length === 1 && flat(run.request).indexOf(title) === 0;
  }

  /* Why each bot was picked, for who wants to know it. */
  function buildWhyFold(run) {
    const reasons = run.items.map(function (item) { return [item.title, teamWhy(item.route, item.worker_slug, run.host_slug, true)]; })
      .filter(function (reason) { return reason[1] !== ""; });
    const gate = gateText(run.gate);
    if (!gate && reasons.length === 0) return null;
    const fold = makeFold("why:" + run.id, el("summary", "team-fold-head", t("teamWhyFold")), "team-fold team-why-fold");
    if (gate) fold.appendChild(el("p", "team-why", gate));
    reasons.forEach(function (reason) {
      const part = el("div", "team-why-part");
      if (run.items.length > 1) part.appendChild(el("strong", "", reason[0]));
      part.appendChild(el("p", "team-why", reason[1]));
      fold.appendChild(part);
    });
    const facts = runFacts(run);
    if (facts.length > 0) fold.appendChild(makeFacts(facts));
    return fold;
  }

  function dayAndTime(raw) {
    const date = new Date(raw);
    if (Number.isNaN(date.getTime())) return safeStr(raw);
    return date.toLocaleString(state.lang === "ko" ? "ko-KR" : "en-GB", { day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit", hour12: false });
  }

  /* `where`: "chat" below the message with the request, "page" with the whole request on a page of its
     own, "team" in a list. */
  function buildRunCard(run, where) {
    const over = !isRunOpen(run);
    const waits = runWaits(run);
    const card = el("article", "team-run" + (waits ? " is-waiting" : ""));
    card.setAttribute("tabindex", "-1");
    card.setAttribute("data-action", "run:" + run.id);
    const head = el("div", "team-run-head");
    if (where === "page") head.appendChild(el("h3", "section-label", t("teamAsked")));
    else head.appendChild(el(where === "chat" ? "span" : "h4", "team-run-title", where === "chat" ? t("navTeam") : run.request));
    const side = el("div", "team-run-side");
    if (run.dry_run) side.appendChild(el("span", "meta-pill is-dry", t("teamDry")));
    side.appendChild(el("span", "task-time", where === "page" ? dayAndTime(run.created_at) : rowTime(run.created_at)));
    side.appendChild(makeTeamPill("teamRun", runWord(run) || "done"));
    head.appendChild(side);
    card.appendChild(head);
    if (where === "page") card.appendChild(el("div", "msg-body team-run-asked", run.request));

    const question = hostQuestion(run);
    if (question) card.appendChild(buildConfirmCard(question, false));

    if (run.items.length > 0) {
      const list = el("ol", "team-items");
      run.items.forEach(function (item) { list.appendChild(buildRunItem(run, item)); });
      card.appendChild(list);
    }
    if (run.result) {
      const answer = el("div", "team-answer");
      answer.appendChild(el(where === "page" ? "h3" : "span", "section-label", t("teamAnswer")));
      answer.appendChild(el("div", "msg-body", run.result));
      card.appendChild(answer);
    }
    // A reason that a part already shows is not repeated.
    const said = run.items.some(function (item) { return item.error === run.error; });
    if (run.error && !said) appendEndReason(card, run);
    const why = buildWhyFold(run);
    if (why) card.appendChild(why);

    const actions = el("div", "creator-actions");
    const busy = teamUi.busy.has(run.id);
    if (run.state === "awaiting_approval") {
      // A plan can come just where a finger comes down, like the question of a task.
      noteQuestion("plan:" + run.id);
      actions.appendChild(makeButton("run-approve:" + run.id, "btn-primary btn-sm", t("teamApprove"), function (event) {
        if (mayAnswer("plan:" + run.id, event)) postRun(runPath(run.id, "/approve"), {}, run.id, "");
      }, busy));
    }
    if (!over) {
      const asked = teamUi.cancelAsk === run.id;
      actions.appendChild(makeButton("run-cancel:" + run.id, (asked ? "btn-danger" : "btn-ghost") + " btn-sm", t(asked ? "teamCancelSure" : "teamCancelRun"), function () {
        if (!asked) { teamUi.cancelAsk = run.id; refreshRuns(); return; }
        cancelRun(run);
      }, busy));
      if (asked) {
        actions.appendChild(makeButton("run-keep:" + run.id, "btn-ghost btn-sm", t("teamCancelKeep"), function () {
          teamUi.cancelAsk = null;
          const view = this.closest("#popup-body, #thread-list");
          refreshRuns();
          const back = view.querySelector("[data-action='run-cancel:" + run.id + "']");
          if (back) back.focus();
        }));
      }
    }
    if (run.cut) {
      const whole = wholeState(run);
      if (whole === "asked") actions.appendChild(el("span", "form-hint", t("teamRunLoading")));
      else actions.appendChild(wholeButton(run.id, whole ? "teamRetry" : "teamShowAll"));
      if (whole && whole !== "asked") card.appendChild(el("p", "msg-error", teamUi.lost.get(run.id)));
    }
    if (actions.childNodes.length > 0) card.appendChild(actions);
    return card;
  }

  /* The server keeps the reason for ever, so it is the same in every language. The page knows it again
     and leaves it out, see stopReason(). */
  function cancelRun(run) {
    teamUi.cancelAsk = null;
    postRun(runPath(run.id, "/cancel"), { reason: TEAM_I18N.en.teamCancelReason }, run.id, "");
  }

  /* Why a run or a part ended without an answer. Something that was stopped has not failed: a quiet
     line, and none when it says nothing new. */
  function appendEndReason(box, entry) {
    if (entry.state !== "cancelled") { box.appendChild(makeErrorNote(entry.error)); return; }
    const why = stopReason(entry.error);
    if (why) box.appendChild(el("p", "team-why", why));
  }

  function wholeButton(runId, label) {
    return makeButton("run-all:" + runId, "btn-ghost btn-sm", t(label), async function () {
      const loads = loadWholeRun(runId);
      refreshRuns();
      await loads;
      flushRender();
      focusAction("run:" + runId);
    });
  }

  function buildRunItem(run, item) {
    const row = el("li", "team-item");
    const slug = item.worker_slug;
    row.appendChild(slug ? makeBotAvatar(slug, "") : el("span", "bot-avatar team-no-bot", "?"));
    const main = el("div", "team-item-main");
    const head = el("div", "team-item-head");
    head.appendChild(el("strong", "", slug ? botName(slug) : t("teamItemNoBot")));
    head.appendChild(makeTeamPill("teamItem", item.state));
    if (item.attempt > 1) head.appendChild(el("span", "meta-pill", tf("teamItemTry", { n: item.attempt })));
    const check = checkOf(run, item);
    if (check) head.appendChild(el("span", "meta-pill" + ({ holds: " is-ok", does_not_hold: " is-paused" }[check] || ""), t("teamChecks_" + check)));
    main.appendChild(head);
    if (!isWholeRequest(run, item)) main.appendChild(el("div", "team-item-title", item.title));
    const notes = pickNotes(item.route, run.host_slug).join(" ");
    if (notes) main.appendChild(el("p", "team-why", notes));
    const before = item.depends_on.filter(function (n) {
      const other = run.items.find(function (i) { return i.ordinal === n; });
      return other && other.state !== "done";
    });
    if (item.state === "waiting" && before.length > 0 && isRunOpen(run)) {
      const names = before.map(function (n) {
        return "'" + run.items.find(function (i) { return i.ordinal === n; }).title + "'";
      });
      main.appendChild(el("p", "team-why", tf("teamItemAfter", { list: names.join(", ") })));
    }
    // Nothing of a plan is folded away before it is approved.
    if (TEAM_OPEN_ITEMS.indexOf(item.state) >= 0) appendItemBrief(main, item, run.state === "awaiting_approval");
    // With a result the correction sits below it, out of the way of the answer.
    let correctIn = main;
    if (item.result && item.state !== "needs_owner") {
      const fold = makeFold("result:" + item.id, el("summary", "team-fold-head", t("teamItemResult")), "team-fold");
      fold.appendChild(el("div", "msg-body", item.result));
      main.appendChild(fold);
      correctIn = fold;
    }
    if (item.error) appendEndReason(main, item);

    if (item.state === "needs_confirm" && item.task_id) {
      const task = state.tasksById.get(item.task_id);
      if (task && task.state === "needs_confirm") main.appendChild(buildConfirmCard(task, false));
      else main.appendChild(makeButton("item-task:" + item.id, "btn-confirm btn-sm team-inline-btn", t("teamSeeTask"), function () { openInspector(item.task_id); }));
    }
    if (item.state === "needs_owner") main.appendChild(buildOwnerQuestion(run, item));
    if (slug && item.route && ["done", "failed", "skipped", "cancelled"].indexOf(item.state) >= 0) correctIn.appendChild(buildCorrection(run, item));
    row.appendChild(main);
    return row;
  }

  /* What the bot is asked to do, to read before a plan starts. Some parts are only their title. */
  function appendItemBrief(box, item, open) {
    const text = safeStr(item.prompt).trim();
    const checks = item.done_when || [];
    if ((!text || text === safeStr(item.title).trim()) && checks.length === 0) return;
    const fold = makeFold("ask:" + item.id, el("summary", "team-fold-head", t("teamItemBrief")), "team-fold", open);
    fold.appendChild(el("div", "msg-body", text));
    if (checks.length > 0) fold.appendChild(el("p", "team-why", tf("teamItemDoneWhen", { list: checks.join("; ") })));
    box.appendChild(fold);
  }

  function buildOwnerQuestion(run, item) {
    const box = el("div", "team-ask");
    const unknown = item.ask_owner === "outcome_unknown";
    box.appendChild(el("p", "", t(unknown ? "teamAskOutcome" : "teamAskNoBot")));
    const task = unknown && item.task_id ? state.tasksById.get(item.task_id) : null;
    // What stands right above is not repeated.
    if (task && task.error_text && task.error_text !== item.error) box.appendChild(el("p", "team-why", tf("teamAskReported", { text: safeStr(task.error_text) })));
    const row = el("div", "confirm-choices");
    const key = run.id + ":" + item.ordinal;
    noteQuestion("part:" + key);
    const answer = function (action, label, className) {
      const btn = makeButton("answer:" + key + ":" + action, className, t(label), function (event) {
        if (mayAnswer("part:" + key, event)) postRun(runPath(run.id, "/items/" + item.ordinal + "/resolve"), { action: action }, key, "");
      }, teamUi.busy.has(key));
      row.appendChild(btn);
    };
    if (unknown) answer("done", "teamAnswerDone", "btn-primary btn-sm");
    answer("retry", "teamAnswerRetry", "btn-ghost btn-sm");
    answer("stop", "teamAnswerStop", "btn-ghost btn-sm");
    box.appendChild(row);
    return box;
  }

  /* "Was another bot better for this?" teaches the report, and runs nothing again. */
  function buildCorrection(run, item) {
    const own = item.worker_slug === run.host_slug ? "host" : item.worker_slug;
    const options = [["", t("teamShouldPick")], ["host", botName(run.host_slug) + " (" + t("teamToHost") + ")"]]
      .concat(botOptions(runRoster(run)))
      .filter(function (option) { return option[0] !== own; });
    if (item.owner_worker && !options.some(function (o) { return o[0] === item.owner_worker; })) {
      options.push([item.owner_worker, botName(item.owner_worker)]);
    }
    const label = el("label", "team-correct");
    label.appendChild(el("span", "", t("teamShould")));
    const key = run.id + ":" + item.ordinal;
    const select = makeSelect("correct:" + key, options, item.owner_worker || "", function (slug) {
      if (slug) postRun(runPath(run.id, "/items/" + item.ordinal + "/worker"), { slug: slug }, key, t(run.dry_run ? "teamShouldSavedTest" : "teamShouldSaved"));
    });
    select.disabled = teamUi.busy.has(key);
    label.appendChild(select);
    return label;
  }

  /* --- Runs in a chat --- */
  /* A chat has messages and runs. */
  function isTeamRun(entry) {
    return Array.isArray(entry.items);
  }

  function withAvatar(slug, row) {
    const wrap = el("div", "msg-row-with-avatar");
    wrap.appendChild(makeBotAvatar(slug, "is-sm"));
    wrap.appendChild(row);
    return wrap;
  }

  /* Bots whose text is quoted in a brief. */
  function quotedBots(prompt) {
    const found = [];
    const tag = /<team-result from="@([a-z0-9-]+)"/g;
    for (let hit = tag.exec(safeStr(prompt)); hit; hit = tag.exec(safeStr(prompt))) found.push(hit[1]);
    return unique(found);
  }

  /* For a team task the owner sees everything the bot will be told, and whose text is in it. */
  function appendTeamBrief(card, task) {
    if (!isTeamTask(task)) return;
    const quoted = quotedBots(task.prompt);
    if (quoted.length > 0) card.appendChild(el("p", "msg-confirm-note", tf("teamConfirmFrom", { bots: quoted.map(atBot).join(", ") })));
    const fold = makeFold("brief:" + task.id, el("summary", "team-fold-head", t("teamConfirmBrief")), "team-fold");
    fold.appendChild(el("pre", "code-block is-text", task.prompt));
    card.appendChild(fold);
  }

  /* A run that waits for the owner without a task: its plan, or a question of the host. */
  function isTeamQuestion(run) {
    return isRunOpen(run) && (run.state === "awaiting_approval" || run.items.some(function (item) { return item.state === "needs_owner"; }));
  }

  /* The work itself, or a line why there is none. */
  function buildRunPage(id, run) {
    if (run) return buildRunCard(run, "page");
    const box = el("div", "empty-state team-run-none", teamUi.lost.get(id) || t("teamRunLoading"));
    if (teamUi.lost.has(id)) box.appendChild(wholeButton(id, "teamRetry"));
    return box;
  }

  /* Always the whole texts, also when the work goes on while the page is open. */
  function renderRunPage(id) {
    const run = findRun(id);
    askWholeRun(id, run);
    const box = byId("pg-run");
    if (isTeamHeld(box)) { state.dirty.team = true; return; }
    keepRunFocus(box, function () {
      reconcileChildren(box, [id], function () { return "run:" + id; }, function () {
        return run ? runSig(run, "page") : JSON.stringify([state.lang, teamUi.lost.get(id)]);
      }, function () { return buildRunPage(id, run); });
    });
  }

  PAGES.run = {
    size: "page", node: "pg-run", marks: ["team", "chat"],
    title: function () { return t("pageRun"); },
    open: function (id) {
      teamUi.cancelAsk = null;
      // What failed before may work now.
      teamUi.asked.delete(id);
      teamUi.lost.delete(id);
    },
    draw: renderRunPage
  };

  function bindTeam() {
    byId("team-save").addEventListener("click", saveTeam);
    byId("team-discard").addEventListener("click", discardTeam);
    const more = byId("team-runs-more");
    more.setAttribute("data-action", "team-runs-more");
    more.addEventListener("click", function () {
      state.filter = "team";
      openPopup("activity");
    });
    window.addEventListener("beforeunload", function (e) {
      if (isTeamDirty() || isAnyBotDirty()) e.preventDefault();
    });
    bindBotEditor();
  }

