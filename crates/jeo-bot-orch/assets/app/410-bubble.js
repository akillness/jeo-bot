  /* --- Explanations: a small "i" beside a name, and a speech bubble that goes away again --- */
  // Who does not read these could lose something, send something out or let somebody in. So they
  // are never hidden behind an "i".
  const STAYS = new Set([
    "confirmAgent", "confirmFolder", "confirmTitle", "confirmFromChannel", "confirmAfterChannel", "confirmFromBots",
    "teamConfirmFrom", "teamAskOutcome", "teamAskNoBot", "teamAskReported",
    "codingModeHint", "teamMayChangeHint", "teamApprovalHint", "botEditAccessUp", "botEditCodeFolderNeeded",
    "botEditMcpHint", "teamPlannerRulesHint", "botEditFolderHint", "botEditToolsHint", "botEditAccessFull",
    "sessionPostHint", "sessionPollOnceHint", "chipPost", "teamJevHint", "teamMemoryHint", "teamJevElsewhere",
    "channelSecurityNote", "aiKeyNote", "providersVaultErrorHint",
    "hostPairHint", "hostPairLocalOnly", "hostPairIosHint", "hostPairSubtitle", "hostTunnelHint", "hostNoAddress", "authSubtitle",
    "botRemoveHost", "botRemoveRun", "botRemoveRuns", "teamRemoveAlso", "teamRemovedNote", "teamOffWarn",
    "hideOlderNote", "startAgainNote", "aboutDeleteNote",
    "uncheckedNote", "teamReportNote", "evolveCuaDisabledDesc", "evolveCuaEnabledDesc", "evolveRattleNote",
    "teamJevStrictNote", "testDone", "lookOnly", "channelEmpty", "noAiLine",
    "botEditSoulLocked", "botEditFolderLocked", "botAccessHint", "teamConflict", "teamClash",
    "hostOwnerOnly", "hostRemoteNote", "startAiHint", "startBotsHint", "plusTestFixed", "plusFolderPhone"
  ]);
  // Of the page "phone" only what is called "...Tip" may go into a bubble.
  const STAYS_LIKE = /^confirmAsk_|Err|^channelProblem_|^botEditFolder_|^botEditNeed_|^teamNeed_|^teamBad|^evolveRollbackPrompt|^phone(?!.*[tT]ip$)/;

  let bubbleCount = 0;

  function hasPopover() {
    return "popover" in HTMLElement.prototype;
  }

  /* The "i" and its bubble. The browser opens it, and closes it by a second click, by Escape or by
     a tap anywhere else. It never opens by hovering. */
  function infoDot(nameText, key, vars) {
    bubbleCount += 1;
    const id = "tip-" + bubbleCount;
    const both = document.createDocumentFragment();
    const button = el("button", "info");
    button.type = "button";
    button.setAttribute("aria-label", tf("aboutTip", { name: nameText }));
    button.setAttribute("data-action", "info:" + key);
    button.appendChild(makeSvgIcon("info", ""));
    const bubble = el("div", "tip", tf(key, vars || {}));
    bubble.id = id;
    bubble.setAttribute("role", "note");
    if (hasPopover()) {
      button.setAttribute("popovertarget", id);
      bubble.setAttribute("popover", "auto");
      bubble.addEventListener("beforetoggle", function (e) { if (e.newState === "open") placeBubble(button, bubble); });
      // What was not drawn because of the open bubble can be drawn now.
      bubble.addEventListener("toggle", function (e) { if (e.newState === "closed") flushHeldCards(); });
    } else {
      button.setAttribute("aria-expanded", "false");
      button.setAttribute("aria-controls", id);
      button.addEventListener("click", function () {
        const open = bubble.classList.contains("is-open");
        closeBubble();
        if (open) return;
        bubble.classList.add("is-open");
        button.setAttribute("aria-expanded", "true");
        bubble.scrollIntoView({ block: "nearest" });
      });
    }
    both.appendChild(button);
    both.appendChild(bubble);
    return both;
  }

  /* A sentence with an "i" at its end. The last words and the "i" stay on one line: alone it would belong to
     nothing. */
  function textWithDot(className, text, nameText, key, vars) {
    const line = el("div", className);
    const words = text.split(" ");
    const end = el("span", "text-end", words.splice(-3).join(" "));
    end.appendChild(infoDot(nameText, key, vars));
    line.appendChild(el("span", "", words.length > 0 ? words.join(" ") + " " : ""));
    line.appendChild(end);
    return line;
  }

  function staysVisible(key) {
    return STAYS.has(key) || STAYS_LIKE.test(key);
  }

  /* The only way to explain a control: an "i" with a bubble, or for the texts of STAYS a line that is
     always seen. A screen reader says the text with the control, and nothing has to be opened for it. */
  function explain(control, nameText, key, vars) {
    const stays = staysVisible(key);
    const made = stays ? el("p", "form-hint", tf(key, vars || {})) : infoDot(nameText, key, vars);
    const note = stays ? made : made.lastChild;
    if (stays) note.id = "why-" + (bubbleCount += 1);
    else made.firstChild.setAttribute("data-action", "info:" + (control.getAttribute("data-action") || control.id || key));
    control.setAttribute("aria-describedby", note.id);
    return made;
  }

  /* The bubble stands above its button. It stands below when it would cover the head of the page there, or
     the heading that its word belongs to. A browser that cannot place it beside its button shows a box
     above the message field, or below the head of the page when the button is down there. */
  function placeBubble(button, bubble) {
    bubble.classList.add("is-measured");
    const height = bubble.offsetHeight + 16;
    bubble.classList.remove("is-measured");
    const at = button.getBoundingClientRect();
    if (!(window.CSS && CSS.supports && CSS.supports("position-area", "top"))) {
      bubble.classList.toggle("is-high", at.bottom > window.innerHeight - 84 - height);
      return;
    }
    const isInHead = Boolean(button.closest(".popup-head, .list-head"));
    const page = button.closest(".popup-page");
    const ends = page ? [dom.popupBody.getBoundingClientRect().top] : [0];
    if (page) {
      page.querySelectorAll("h3, .menu-group-title").forEach(function (heading) {
        const end = heading.getBoundingClientRect().bottom;
        if (end > 0 && end <= at.top + at.height / 2) ends.push(end);
      });
    }
    bubble.classList.toggle("is-below", isInHead || at.top - height < Math.max.apply(null, ends));
  }

  function openBubble() {
    return document.querySelector(hasPopover() ? ".tip:popover-open" : ".tip.is-open");
  }

  function isBubbleOpen() {
    return Boolean(openBubble());
  }

  /* A part of the page is not drawn again while its bubble is read. */
  function holdsBubble(part) {
    const bubble = openBubble();
    return Boolean(bubble) && part.contains(bubble);
  }

  function closeBubble() {
    const bubble = openBubble();
    if (!bubble) return;
    if (hasPopover()) { bubble.hidePopover(); return; }
    bubble.classList.remove("is-open");
    bubble.previousElementSibling.setAttribute("aria-expanded", "false");
    flushHeldCards();
  }

  function bindBubbles() {
    // Older iPhones do not close it by a tap outside. The tap still does what it is there for.
    document.addEventListener("pointerdown", function (e) {
      const bubble = openBubble();
      if (bubble && !bubble.contains(e.target) && !bubble.previousElementSibling.contains(e.target)) closeBubble();
    }, true);
  }

  let toSay = [];

  /* One sentence for a screen reader, also while a page lies over the conversation. The same sentence
     twice is read twice, and two at the same time are read one after the other. */
  function say(text) {
    toSay.push(text);
    if (toSay.length > 1) return;
    dom.say.textContent = "";
    window.setTimeout(function () {
      dom.say.textContent = toSay.join(". ");
      toSay = [];
    }, 50);
  }

  /* --- A field and a switch with their name and their explanation --- */
  /* `hint`: the key of a text, [key, vars], or a text that is shown as it is. */
  function describeControl(control, label, hint) {
    if (!hint) return null;
    const key = Array.isArray(hint) ? hint[0] : hint;
    if (t(key) !== key) return explain(control, label, key, Array.isArray(hint) ? hint[1] : {});
    const note = el("p", "form-hint", hint);
    note.id = "why-" + (bubbleCount += 1);
    control.setAttribute("aria-describedby", note.id);
    return note;
  }

  /* The name, and its "i" beside it, never inside it. Returns the line that stays visible, if it is one. */
  function addName(box, control, label, className, hint) {
    const row = el("div", "field-name");
    const name = el("label", className, label);
    if (!control.id) control.id = "field-" + control.name.replace(/[^a-z0-9-]+/gi, "-");
    name.htmlFor = control.id;
    row.appendChild(name);
    box.appendChild(row);
    const note = describeControl(control, label, hint);
    if (!note || note.localName === "p") return note;
    row.appendChild(note);
    return null;
  }

  function makeField(label, control, hint) {
    const wrap = el("div", "team-field");
    const line = addName(wrap, control, label, "compact-label", hint);
    wrap.appendChild(control);
    if (line) wrap.appendChild(line);
    return wrap;
  }

  function makeSwitch(action, label, hint, checked, onChange, disabled) {
    const wrap = el("div", "team-switch" + (disabled ? " is-disabled" : ""));
    const box = el("input");
    box.type = "checkbox";
    box.setAttribute("role", "switch");
    nameControl(box, action);
    box.checked = Boolean(checked);
    box.disabled = Boolean(disabled);
    box.addEventListener("change", function () { onChange(box.checked); });
    const text = el("div", "team-switch-text");
    const line = addName(text, box, label, "team-switch-label", hint);
    if (line) text.appendChild(line);
    wrap.appendChild(text);
    wrap.appendChild(box);
    return wrap;
  }
