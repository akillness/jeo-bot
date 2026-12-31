// The message field.
import assert from "node:assert/strict";
import test from "node:test";
import { BASICS, FakeNode, pageParts } from "./page-parts.mjs";

test("in a channel session, posting and asking the bot are two different buttons", { skip: "the write row of the session card is gone, the message field gets its own test" }, async () => {
  const calls = [];
  const note = (name) => (...args) => { calls.push([name, ...args]); return true; };
  const dom = { promptInput: new FakeNode("textarea"), roleChatBtn: { click: note("chat role") } };
  const state = { isOwner: true, bots: [], rooms: [{ id: "r1", members: ["nubi", "tok"] }], sessionDrafts: {}, thinkingLevels: [], composerRole: "coding", lang: "en" };
  const { page, texts } = pageParts([...BASICS, "buildSessionCard", "askInSession", "getRoomById", "roomCallExample", "atBot"], {
    state, dom, DEFAULT_THINKING: [],
    dispatchSession: note("dispatch"), openSessionInChat: note("open"), showToast: note("toast")
  });
  const card = page.buildSessionCard({ id: 7, kind: "slack", title: "news", bot_slug: "jeo" });
  const field = card.all((n) => n.placeholder === texts.sessionWrite_channel)[0];
  field.value = "Release at 5";
  field.listeners.input();

  const ask = card.action("session-ask:7");
  assert.equal(ask.textContent, "Ask the bot");
  ask.click();
  assert.deepEqual(calls.splice(0), [["open", 7], ["chat role"]], "asking posts nothing");
  assert.equal(dom.promptInput.value, "Release at 5");
  assert.equal(FakeNode.focused, dom.promptInput);

  const post = card.action("session-dispatch:7");
  assert.equal(post.textContent, "Post to channel");
  await post.click();
  assert.deepEqual(calls.splice(0), [["dispatch", 7, "Release at 5", "send"]]);
  card.action("session-poll:7").click();
  assert.deepEqual(calls.splice(0), [["dispatch", 7, "", "poll_once"]]);

  // Enter must not publish what was meant for the bot.
  const enter = (node, more) => node.listeners.keydown({ key: "Enter", preventDefault() {}, ...more });
  field.value = "what is our revenue?";
  enter(field, { isComposing: true });
  assert.deepEqual(calls, [], "a Korean syllable is still being typed");
  enter(field);
  assert.deepEqual(calls.splice(0), [["open", 7], ["chat role"]], "Enter asks the bot and posts nothing");
  assert.equal(dom.promptInput.value, "what is our revenue?");
  field.value = " ";
  enter(field);
  assert.deepEqual(calls.splice(0), [["toast", texts.toastEmptyPrompt, "warn"]]);

  // Touch screens show no tooltips, so each button is explained in the card.
  for (const [button, hint] of [["ask", "sessionAskHint"], ["dispatch", "sessionPostHint"], ["poll", "sessionPollOnceHint"]]) {
    const id = card.action(`session-${button}:7`).getAttribute("aria-describedby");
    const line = card.all((n) => n.id === id)[0];
    assert.ok(line.textContent.endsWith(texts[hint]), hint);
  }

  const own = page.buildSessionCard({ id: 8, kind: "direct", title: "mine", bot_slug: "jeo" });
  assert.equal(own.action("session-dispatch:8").textContent, texts.sessionDispatchBtn);
  assert.equal(own.action("session-ask:8"), undefined, "a normal session has one way to write");
  const talk = own.all((n) => n.placeholder === texts.sessionWrite_direct)[0];
  talk.value = "hello";
  enter(talk);
  assert.deepEqual(calls, [["dispatch", 8, "hello", "send"]], "there Enter still sends");

  state.isOwner = false;
  const phone = page.buildSessionCard({ id: 7, kind: "slack", title: "news", bot_slug: "jeo" });
  assert.deepEqual(["ask", "dispatch", "poll"].map((name) => Boolean(phone.action(`session-${name}:7`))), [true, false, false], "a paired device never speaks in a channel");

  // Only the short name calls a bot, so the field shows one.
  const room = page.buildSessionCard({ id: 9, kind: "room", title: "war room", room_id: "r1" });
  assert.ok(room.all((n) => /@nubi/.test(n.placeholder))[0]);
});

test("the message field says to whom it goes, also to a screen reader", () => {
  for (const lang of ["en", "ko"]) {
    const dom = new Proxy({}, { get: (all, name) => (all[name] ??= new FakeNode("div")) });
    const state = { composerRole: "chat", selectedBot: "", activeRoomDetail: null, roomDetailLoadingId: null };
    let chat = null;
    const { page, texts } = pageParts([...BASICS, "syncComposerRoleUi"], {
      dom, state, getActiveSession: () => null, chatInfo: () => chat, currentChatKey: () => "", findBot: (slug) => (slug ? { slug } : null), botName: () => "Nubi"
    }, lang);
    const said = () => {
      page.syncComposerRoleUi();
      assert.equal(dom.promptInputLabel.textContent, dom.promptInput.getAttribute("placeholder"));
      return dom.promptInputLabel.textContent;
    };
    assert.equal(said(), texts.fieldNobody, "no bot, no name with a hole in it");
    state.selectedBot = "nubi";
    assert.equal(said(), texts.fieldBot.replace("{bot}", "Nubi"));
    chat = { kind: "channel" };
    assert.equal(said(), texts.fieldChannel.replace("{bot}", "Nubi"));
  }
});
