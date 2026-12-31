  /* --- Explanations: a small "i" beside a name, and a speech bubble that goes away again --- */
  // Who does not read these could lose something, send something out or let somebody in. So they
  // are never hidden behind an "i".
  const STAYS = new Set([
    "confirmAgent", "confirmFolder", "confirmTitle", "confirmFromChannel", "confirmAfterChannel", "confirmFromBots",
    "teamConfirmFrom", "teamAskOutcome", "teamAskNoBot", "teamAskReported",
    "codingModeHint", "teamMayChangeHint", "teamApprovalHint", "botEditAccessUp", "botEditCodeFolderNeeded",
    "botEditMcpHint", "teamPlannerRulesHint", "botEditFolderHint", "botEditToolsHint", "botEditAccessFull",
    "sessionPostHint", "sessionPollOnceHint", "teamJevHint", "teamMemoryHint", "teamJevElsewhere",
    "channelSecurityNote", "aiKeyNote", "providersVaultErrorHint",
    "hostPairHint", "hostPairLocalOnly", "hostPairIosHint", "hostPairSubtitle", "hostTunnelHint", "hostNoAddress", "authSubtitle",
    "botRemoveHost", "botRemoveRun", "botRemoveRuns", "teamRemoveAlso", "teamRemovedNote", "teamOffWarn",
    "hideOlderNote", "startAgainNote", "aboutDeleteNote",
    "uncheckedNote", "teamReportNote", "evolveCuaDisabledDesc", "evolveCuaEnabledDesc", "evolveRattleNote",
    "teamJevStrictNote", "testDone", "lookOnly", "channelEmpty", "noAiLine",
    "botEditSoulLocked", "botEditFolderLocked", "botAccessHint", "teamConflict", "teamClash",
    "hostOwnerOnly", "hostRemoteNote", "startAiHint", "startBotsHint"
  ]);
  const STAYS_LIKE = /^confirmAsk_|Err|^channelProblem_|^botEditFolder_|^botEditNeed_|^teamNeed_|^teamBad/;

  let bubbleCount = 0;

  /* The "i" and its bubble. The browser opens and closes it: by a click, Escape or a tap elsewhere. */
  function infoDot(nameText, key, vars) {
    bubbleCount += 1;
    const id = "tip-" + bubbleCount;
    const both = document.createDocumentFragment();
    const button = el("button", "info");
    button.type = "button";
    button.setAttribute("popovertarget", id);
    button.setAttribute("aria-label", tf("aboutTip", { name: nameText }));
    button.appendChild(makeSvgIcon("info", ""));
    const bubble = el("div", "tip", tf(key, vars || {}));
    bubble.id = id;
    bubble.setAttribute("popover", "auto");
    bubble.setAttribute("role", "note");
    both.appendChild(button);
    both.appendChild(bubble);
    return both;
  }

  /* The only way to explain a control: an "i", or a line that is always seen. */
  function explain(control, nameText, key, vars) {
    const stays = STAYS.has(key) || STAYS_LIKE.test(key);
    const both = stays ? null : infoDot(nameText, key, vars);
    const note = stays ? el("p", "form-hint", tf(key, vars || {})) : both.lastChild;
    if (!note.id) note.id = "why-" + (bubbleCount += 1);
    control.setAttribute("aria-describedby", note.id);
    return both || note;
  }

  function isBubbleOpen() {
    return Boolean(document.querySelector(".tip:popover-open"));
  }

  /* One sentence for a screen reader. The same sentence twice is read twice. */
  function say(text) {
    dom.say.textContent = "";
    window.setTimeout(function () { dom.say.textContent = text; }, 50);
  }

  function makeField(label, control, hint) {
    const wrap = el("label", "team-field");
    wrap.appendChild(el("span", "compact-label", label));
    wrap.appendChild(control);
    const note = describeControl(control, label, hint);
    if (note) wrap.appendChild(note);
    return wrap;
  }

  function makeSwitch(action, label, hint, checked, onChange, disabled) {
    const wrap = el("label", "team-switch" + (disabled ? " is-disabled" : ""));
    const box = el("input");
    box.type = "checkbox";
    box.setAttribute("role", "switch");
    nameControl(box, action);
    box.checked = Boolean(checked);
    box.disabled = Boolean(disabled);
    box.addEventListener("change", function () { onChange(box.checked); });
    const text = el("span", "team-switch-text");
    text.appendChild(el("span", "team-switch-label", label));
    const note = describeControl(box, label, hint);
    if (note) text.appendChild(note);
    wrap.appendChild(text);
    wrap.appendChild(box);
    return wrap;
  }

