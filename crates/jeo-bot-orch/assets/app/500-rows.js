  /* --- The list "Chats": one row is a bot, a group or a Slack or Discord channel --- */
  const LIST_I18N = {
    en: {
      listTitle: "Chats",
      openList: "Open the list of chats",
      listSearch: "Search bots and messages",
      listSearchNote: "Only names and the newest messages are searched.",
      listNothing: "Nothing found.",
      listNobody: "You have no bot yet.",
      noBotErr: "Add a bot first.",
      listShow: "Show only",
      listAll: "All",
      listBots: "Bots",
      listGroups: "Groups",
      listChannels: "Channels",
      listArchived: "Archived",
      listLoading: "Loading…",
      listNoArchived: "You have archived nothing yet.",
      addGroup: "New group",
      addBot: "Add a bot",
      addChannel: "Connect Slack or Discord",
      rowLeads: "Leads the team",
      rowWaits: "{n} waiting for you",
      rowWorking: "working…",
      rowPaused: "paused",
      rowCannot: "Cannot answer yet",
      rowOff: "Not connected",
      rowNew: "new answer",
      rowListens: "Answers new messages",
      rowSilent: "Does not listen now",
      rowGroup: "Group",
      rowGroupGone: "Group, removed",
      rowMore: "More for: {name}",
      chatGone: "{name} was removed somewhere else.",
      aboutGone: "This was removed somewhere else.",
      aboutHere: "This conversation",
      aboutName: "Name of the conversation",
      aboutEarlier: "Earlier conversations",
      aboutAll: "Show all",
      aboutHide: "Hide older messages",
      hideOlderNote: "Nothing is deleted. They come back when JeoBts restarts.",
      aboutDeleteNote: "The conversation goes away. What the bot did is kept, and Activity shows the newest of it.",
      aboutPaused: "Paused. Nobody can write here until you choose Resume.",
      aboutResumed: "The conversation goes on.",
      aboutArchived: "Archived. Press the search field of the list to find it under Archived.",
      aboutRestored: "The conversation is back.",
      aboutNoEarlier: "No conversation is stored yet.",
      aboutTasks: "Requests: {n}",
      aboutBot: "The bot",
      aboutEdit: "Edit {bot}",
      aboutAccess_readonly: "only reads",
      aboutAccess_worktree_write: "may change files",
      aboutAccess_full: "full access",
      aboutAi: "AI: {model}",
      aboutThink: "Thinking: {level}",
      aboutTeam: "Team",
      aboutTeamOne: "On · leads 1 bot",
      aboutTeamMany: "On · leads {n} bots",
      aboutTeamRole: "Its work in the team",
      aboutMembers: "Members",
      aboutHops: "Passes between bots: {a} of {b}",
      aboutTurns: "Answers: {a} of {b}",
      aboutLimits: "How far they may go",
      aboutLimitsTip: "Counted from your last message. At the limit the bots stop and wait for you.",
      aboutStopGroup: "Stop the group",
      aboutAsSet: "As set for each bot",
      pass_queued: "waits its turn",
      pass_running: "working…",
      pass_done: "answered",
      pass_quiet: "had nothing to add",
      pass_capped: "limit reached",
      pass_cancelled_by_stop: "stopped",
      pass_dead_mail: "could not answer",
      aboutChannel: "The channel",
      aboutListen: "Answer new messages",
      aboutListenTip: "JeoBts looks for new messages, and {bot} answers them in the channel. This works while JeoBts runs.",
      aboutEvery: "Seconds between two looks",
      aboutTest: "Test only",
      aboutTestTip: "JeoBts only reads the new messages. No AI is asked and nothing is posted.",
      aboutLastLook: "Last look: {time}",
      aboutLastErr: "Last error: {text}",
      aboutPollOnce: "Look for new messages now",
      aboutThread: "Conversation for one thread",
      aboutCounts: "Checks: {polls} · Messages: {seen} · Handled: {done} · Answers: {answers} · Errors: {errors}",
      aboutLog: "Events and log",
      aboutMention: "Answers only messages with an @mention",
      aboutChannelId: "Channel ID: {id}",
      aboutAnswers: "{bot} answers here",
      aboutMain: "Conversation for the whole channel",
      startAgain: "Start again from now",
      startAgainNote: "Messages that wait now get no answer.",
      more: "More",
      channelMissing: "Not connected yet. JeoBts does not find these variables on this computer: {names}.",
      channelNoWay: "Not connected yet. To hear new messages it needs a bot token and a channel ID.",
      channelNoPost: "Not connected yet. To post a message it needs a bot token and a channel ID, or a webhook.",
      sessionConfirmDelete: "Delete it now",
      sessionToastUpdated: "Saved.",
      sessionToastDeleted: "The conversation is deleted.",
      sessionRoomMembersErr: "Choose at least one bot.",
      botConfirmRemove: "Delete it and its memory",
      botToastCreated: "New bot: ",
      botToastPaused: "Paused: ",
      botToastResumed: "Works again: ",
      botToastRemoved: "Removed: ",
      botUsedErr: "{bot} still answers in {channels}. Choose another bot there, or remove the connection first.",
      kindRoom: "Group",
      roomRemove: "Remove the group",
      roomConfirmRemove: "Delete it and its messages",
      roomToastCreated: "New group: ",
      roomToastRemoved: "The group is removed.",
      roomToastNobody: "Sent, but nobody answers, because no bot was called. Write for example {bot}.",
      roomUsedErr: "This group still answers in {channels}. Choose another group there, or remove the connection first.",
      channelsEmpty: "No channel is connected yet.",
      connectChannelBtn: "Connect Slack or Discord",
      channelEdit: "Edit the connection",
      channelEditTitle: "Edit the connection",
      channelRemove: "Remove the connection",
      channelConfirmRemove: "Remove it now",
      channelRecentEvents: "Newest events",
      channelRecentAudit: "Log",
      channelAuditEmpty: "Nothing has happened yet.",
      channelToastPollStart: "Answers new messages now: ",
      channelToastPollStop: "Does not listen any more: ",
      channelToastCursorReset: "Starts again from now: ",
      channelToastRemoved: "Connection removed: ",
      channelToastSaved: "Connected: ",
      channelToastNext: "Connected: {name}. Now turn on “Answer new messages”.",
      channelAllowedAis: "Claude, Pi, Jeo or an AI with an API key",
      envToken: "Bot token",
      envSigning: "Signing secret",
      envPubkey: "Public key",
      envReady: "found",
      envMissing: "not found",
      envUnset: "not set",
      ingressTitle: "Addresses for webhooks",
      ingressSubtitle: "Enter these in the developer portal of Slack or Discord. “Answer new messages” works without them.",
      ingressSlackSig: "Signature is checked",
      ingressDiscordSig: "Signature is checked",
      botCreateTitle: "Your own bot",
      formName: "Name",
      formGoodAt: "What it is good at",
      formShort: "Short name",
      formShortTip: "You call the bot with @ and this name. Small letters, digits and dashes. Empty: JeoBts makes one.",
      formAi: "AI service",
      formAiModel: "Model",
      formAiTip: "Empty: JeoBts chooses one of your connected AIs. You can change it later.",
      formThink: "Thinking time",
      formModel: "Model",
      defaultOption: "Default",
      botNamePlaceholder: "Mina",
      botDescPlaceholder: "Sums up long reports",
      botSlugPlaceholder: "mina",
      botProviderPlaceholder: "automatic",
      botModelPlaceholder: "automatic",
      botAccessLabel: "What it may do",
      botAccessHint: "Full access can only be given in the terminal.",
      botCreateSubmit: "Add the bot",
      rcName: "Name of the group",
      rcNameExample: "Trip to Busan",
      rcMembers: "Members",
      rcMembersTip: "Only a bot that you call with @ answers. The bots can call each other too.",
      sameName: "More than one bot here is called {name}, so @{name} calls nobody. Write one of these: {bots}",
      rcLimits: "Limits",
      scMaxHops: "Passes between bots",
      rcHopsTip: "How often one bot may call the next one after one message from you.",
      scMaxTurns: "Answers to one message",
      rcTurnsTip: "After so many answers the bots stop and wait for you.",
      roomCreateSubmit: "Make the group",
      channelSecurityNote: "Never type a token or a password here. JeoBts only stores the name of the environment variable that holds it.",
      ccName: "Name of the connection",
      ccNameTip: "Only you see it. Small letters, digits and dashes, for example team-news.",
      ccNameErr: "Use only small letters from a to z, digits and dashes, for example team-news.",
      ccNameTakenErr: "Another connection has this name.",
      ccBot: "Bot that answers",
      ccChannelId: "Channel ID",
      ccChannelIdTip_slack: "Open the details of the channel in Slack. The ID stands at the very bottom.",
      ccChannelIdTip_discord: "Turn on Developer Mode in Discord, then right-click the channel and choose Copy Channel ID.",
      ccIdErr_slack: "The ID of a Slack channel has only capital letters and digits, for example C0123456789.",
      ccIdErr_discord: "The ID of a Discord channel has only digits, for example 123456789012345678.",
      ccTokenEnv: "Variable with the bot token",
      ccTokenTip: "With the token and the channel ID the bot can hear new messages and answer them.",
      ccEnvErr: "Enter the name of the variable, for example {name}, and never the secret itself.",
      ccAllowedUsers: "Who may ask",
      ccAllowedUsersPlaceholder: "everyone, or IDs: U01, U02",
      ccRequireMention: "Answer only messages with an @mention (of anyone)",
      ccMore: "Webhooks and groups",
      ccWebhookEnv: "Variable with the webhook address",
      ccWebhookTip: "With a webhook JeoBts can post in the channel, but not read it.",
      ccPubkeyEnv: "Variable with the public key",
      ccPubkeyTip: "JeoBts uses it to check that a message really comes from Discord.",
      ccSigningEnv: "Variable with the signing secret",
      ccSigningTip: "JeoBts uses it to check that a message really comes from Slack.",
      ccRoom: "Group that answers",
      ccRoomTip: "Then several bots of this group can answer one message.",
      scNoChannelOpt: "None",
      ccAllowedChannels: "Allowed channels (webhooks only)",
      ccAllowedChannelsPlaceholder: "only the channel ID above",
      channelSaveBtn: "Connect",
      scTitle: "Name of the conversation",
      scTitleExample: "Questions about the release",
      scThread: "ID of the thread",
      scThreadTip: "What you post from this conversation goes into this thread. Empty: into the channel.",
      scThreadErr: "The ID of a thread has only digits, for example {name}.",
      createSessionSubmit: "Open the conversation"
    },
    ko: {
      listTitle: "대화",
      openList: "대화 목록 열기",
      listSearch: "봇과 메시지 검색",
      listSearchNote: "이름과 최근 메시지에서만 찾습니다.",
      listNothing: "찾은 것이 없습니다.",
      listNobody: "아직 봇이 없습니다.",
      noBotErr: "먼저 봇을 추가하세요.",
      listShow: "골라 보기",
      listAll: "전체",
      listBots: "봇",
      listGroups: "단체 대화",
      listChannels: "채널",
      listArchived: "보관함",
      listLoading: "불러오는 중…",
      listNoArchived: "아직 보관한 대화가 없습니다.",
      addGroup: "새 단체 대화",
      addBot: "봇 추가",
      addChannel: "Slack · Discord 연결",
      rowLeads: "팀 대표",
      rowWaits: "확인할 일 {n}건",
      rowWorking: "작업 중…",
      rowPaused: "잠시 멈춤",
      rowCannot: "아직 답할 수 없음",
      rowOff: "연결 안 됨",
      rowNew: "새 답변",
      rowListens: "새 메시지에 답하는 중",
      rowSilent: "지금은 듣지 않음",
      rowGroup: "단체 대화",
      rowGroupGone: "삭제된 단체 대화",
      rowMore: "더 보기: {name}",
      chatGone: "다른 곳에서 제거되었습니다: {name}",
      aboutGone: "다른 곳에서 제거되었습니다.",
      aboutHere: "이 대화",
      aboutName: "대화 이름",
      aboutEarlier: "지난 대화",
      aboutAll: "모두 보기",
      aboutHide: "이전 메시지 숨기기",
      hideOlderNote: "삭제되지 않습니다. JeoBts를 다시 시작하면 다시 보입니다.",
      aboutDeleteNote: "대화가 사라집니다. 봇이 한 일은 지워지지 않으며, 활동에는 최근 것만 보입니다.",
      aboutPaused: "일시정지했습니다. 재개를 누르기 전에는 아무도 여기에 쓸 수 없습니다.",
      aboutResumed: "대화를 다시 이어 갈 수 있습니다.",
      aboutArchived: "보관했습니다. 목록의 검색창을 누르면 보관함에서 찾을 수 있습니다.",
      aboutRestored: "대화를 복원했습니다.",
      aboutNoEarlier: "아직 저장된 대화가 없습니다.",
      aboutTasks: "요청 {n}건",
      aboutBot: "봇",
      aboutEdit: "{bot} 편집",
      aboutAccess_readonly: "읽기만 함",
      aboutAccess_worktree_write: "파일 변경 가능",
      aboutAccess_full: "전체 권한",
      aboutAi: "AI: {model}",
      aboutThink: "생각: {level}",
      aboutTeam: "팀",
      aboutTeamOne: "켜짐 · 봇 1개를 이끎",
      aboutTeamMany: "켜짐 · 봇 {n}개를 이끎",
      aboutTeamRole: "팀에서 하는 일",
      aboutMembers: "참여 봇",
      aboutHops: "봇끼리 넘긴 횟수: {b}번 중 {a}번",
      aboutTurns: "답변: {b}개 중 {a}개",
      aboutLimits: "한도",
      aboutLimitsTip: "내 마지막 메시지부터 셉니다. 한도에 닿으면 봇들이 멈추고 기다립니다.",
      aboutStopGroup: "모두 멈추기",
      aboutAsSet: "봇마다 설정한 대로",
      pass_queued: "차례를 기다림",
      pass_running: "작업 중…",
      pass_done: "답함",
      pass_quiet: "덧붙일 말 없음",
      pass_capped: "한도에 닿음",
      pass_cancelled_by_stop: "멈춤",
      pass_dead_mail: "답하지 못함",
      aboutChannel: "채널",
      aboutListen: "새 메시지에 답하기",
      aboutListenTip: "JeoBts가 새 메시지를 확인하고 {bot} 봇이 채널에서 답합니다. JeoBts가 실행 중일 때만 됩니다.",
      aboutEvery: "확인 간격 (초)",
      aboutTest: "시험만 하기",
      aboutTestTip: "새 메시지를 읽기만 합니다. AI에게 묻지 않고 채널에 올리지도 않습니다.",
      aboutLastLook: "마지막 확인: {time}",
      aboutLastErr: "마지막 오류: {text}",
      aboutPollOnce: "지금 새 메시지 확인",
      aboutThread: "스레드 하나의 대화",
      aboutCounts: "확인 {polls}번 · 메시지 {seen}개 · 처리 {done}개 · 답변 {answers}개 · 오류 {errors}번",
      aboutLog: "이벤트와 기록",
      aboutMention: "@멘션이 있는 메시지에만 답함",
      aboutChannelId: "채널 ID: {id}",
      aboutAnswers: "{bot} 봇이 답합니다",
      aboutMain: "채널 전체의 대화",
      startAgain: "지금부터 다시 받기",
      startAgainNote: "지금 기다리는 메시지에는 답하지 않습니다.",
      more: "더 보기",
      channelMissing: "아직 연결되지 않았습니다. 이 컴퓨터에서 찾지 못한 환경 변수: {names}.",
      channelNoWay: "아직 연결되지 않았습니다. 새 메시지를 받으려면 봇 토큰과 채널 ID가 필요합니다.",
      channelNoPost: "아직 연결되지 않았습니다. 메시지를 올리려면 봇 토큰과 채널 ID, 또는 웹훅이 필요합니다.",
      sessionConfirmDelete: "지금 삭제",
      sessionToastUpdated: "저장했습니다.",
      sessionToastDeleted: "대화를 삭제했습니다.",
      sessionRoomMembersErr: "봇을 하나 이상 고르세요.",
      botConfirmRemove: "봇과 기억 모두 삭제",
      botToastCreated: "봇을 추가했습니다: ",
      botToastPaused: "봇을 일시정지했습니다: ",
      botToastResumed: "봇이 다시 일합니다: ",
      botToastRemoved: "봇을 제거했습니다: ",
      botUsedErr: "{bot} 봇이 아직 {channels}에서 답합니다. 거기에서 다른 봇을 고르거나 먼저 연결을 제거하세요.",
      kindRoom: "단체 대화",
      roomRemove: "단체 대화 삭제",
      roomConfirmRemove: "대화와 메시지 모두 삭제",
      roomToastCreated: "단체 대화를 만들었습니다: ",
      roomToastRemoved: "단체 대화를 삭제했습니다.",
      roomToastNobody: "보냈지만 부른 봇이 없어 아무도 답하지 않습니다. 예를 들어 {bot}처럼 쓰세요.",
      roomUsedErr: "이 단체 대화가 아직 {channels}에서 답합니다. 거기에서 다른 단체 대화를 고르거나 먼저 연결을 제거하세요.",
      channelsEmpty: "아직 연결된 채널이 없습니다.",
      connectChannelBtn: "Slack · Discord 연결",
      channelEdit: "연결 수정",
      channelEditTitle: "연결 수정",
      channelRemove: "연결 제거",
      channelConfirmRemove: "지금 제거",
      channelRecentEvents: "최근 이벤트",
      channelRecentAudit: "기록",
      channelAuditEmpty: "아직 아무 일도 없었습니다.",
      channelToastPollStart: "이제 새 메시지에 답합니다: ",
      channelToastPollStop: "더 이상 듣지 않습니다: ",
      channelToastCursorReset: "지금부터 다시 받습니다: ",
      channelToastRemoved: "연결을 제거했습니다: ",
      channelToastSaved: "연결했습니다: ",
      channelToastNext: "연결했습니다: {name}. 이제 ‘새 메시지에 답하기’를 켜 주세요.",
      channelAllowedAis: "Claude, Pi, Jeo 또는 API 키로 쓰는 AI",
      envToken: "봇 토큰",
      envSigning: "Signing Secret",
      envPubkey: "공개키",
      envReady: "있음",
      envMissing: "찾지 못함",
      envUnset: "지정 안 함",
      ingressTitle: "웹훅 주소",
      ingressSubtitle: "Slack이나 Discord의 개발자 포털에 입력하는 주소입니다. ‘새 메시지에 답하기’에는 필요하지 않습니다.",
      ingressSlackSig: "서명 확인",
      ingressDiscordSig: "서명 확인",
      botCreateTitle: "직접 만드는 봇",
      formName: "이름",
      formGoodAt: "잘하는 일",
      formShort: "짧은 이름",
      formShortTip: "@와 이 이름으로 봇을 부릅니다. 영문 소문자, 숫자, 하이픈만 쓰세요. 비우면 자동으로 정합니다.",
      formAi: "AI 서비스",
      formAiModel: "모델",
      formAiTip: "비우면 연결된 AI 중에서 자동으로 고릅니다. 나중에 바꿀 수 있습니다.",
      formThink: "생각하는 시간",
      formModel: "모델",
      defaultOption: "기본값",
      botNamePlaceholder: "미나",
      botDescPlaceholder: "긴 보고서를 짧게 정리",
      botSlugPlaceholder: "mina",
      botProviderPlaceholder: "자동",
      botModelPlaceholder: "자동",
      botAccessLabel: "할 수 있는 일",
      botAccessHint: "전체 권한은 터미널에서만 줄 수 있습니다.",
      botCreateSubmit: "봇 추가",
      rcName: "단체 대화 이름",
      rcNameExample: "부산 여행",
      rcMembers: "참여 봇",
      rcMembersTip: "@로 부른 봇만 답합니다. 봇끼리도 서로 부를 수 있습니다.",
      sameName: "이름이 {name}인 봇이 둘 이상이라 @{name}만으로는 아무도 부르지 못합니다. 대신 이렇게 쓰세요: {bots}",
      rcLimits: "한도",
      scMaxHops: "봇끼리 넘기는 횟수",
      rcHopsTip: "내 메시지 하나에 봇이 다음 봇을 몇 번까지 부를 수 있는지 정합니다.",
      scMaxTurns: "메시지 하나의 답변 수",
      rcTurnsTip: "답변이 이만큼 쌓이면 봇들이 멈추고 기다립니다.",
      roomCreateSubmit: "단체 대화 만들기",
      channelSecurityNote: "토큰이나 비밀번호를 여기에 입력하지 마세요. JeoBts는 그 값이 든 환경 변수의 이름만 저장합니다.",
      ccName: "연결 이름",
      ccNameTip: "나만 보는 이름입니다. 영문 소문자, 숫자, 하이픈만 쓰세요. 예: team-news",
      ccNameErr: "영문 소문자, 숫자, 하이픈만 쓸 수 있습니다. 예: team-news",
      ccNameTakenErr: "이 이름을 쓰는 연결이 이미 있습니다.",
      ccBot: "답하는 봇",
      ccChannelId: "채널 ID",
      ccChannelIdTip_slack: "Slack에서 채널 세부정보를 여세요. 맨 아래에 ID가 있습니다.",
      ccChannelIdTip_discord: "Discord에서 개발자 모드를 켜고 채널을 오른쪽 클릭해 채널 ID 복사를 누르세요.",
      ccIdErr_slack: "Slack 채널 ID는 영문 대문자와 숫자로 되어 있습니다. 예: C0123456789",
      ccIdErr_discord: "Discord 채널 ID는 숫자로만 되어 있습니다. 예: 123456789012345678",
      ccTokenEnv: "봇 토큰이 든 환경 변수",
      ccTokenTip: "토큰과 채널 ID가 있으면 봇이 새 메시지를 받고 답할 수 있습니다.",
      ccEnvErr: "비밀 값이 아니라 환경 변수의 이름을 입력하세요. 예: {name}",
      ccAllowedUsers: "질문할 수 있는 사람",
      ccAllowedUsersPlaceholder: "모두, 또는 ID: U01, U02",
      ccRequireMention: "@멘션이 있는 메시지에만 답하기 (누구를 멘션하든)",
      ccMore: "웹훅과 단체 대화",
      ccWebhookEnv: "웹훅 주소가 든 환경 변수",
      ccWebhookTip: "웹훅만으로는 채널에 올릴 수만 있고 읽을 수는 없습니다.",
      ccPubkeyEnv: "공개키가 든 환경 변수",
      ccPubkeyTip: "메시지가 정말 Discord에서 왔는지 확인하는 데 씁니다.",
      ccSigningEnv: "Signing Secret이 든 환경 변수",
      ccSigningTip: "메시지가 정말 Slack에서 왔는지 확인하는 데 씁니다.",
      ccRoom: "답하는 단체 대화",
      ccRoomTip: "이 단체 대화의 여러 봇이 메시지 하나에 답할 수 있습니다.",
      scNoChannelOpt: "없음",
      ccAllowedChannels: "허용할 채널 (웹훅 전용)",
      ccAllowedChannelsPlaceholder: "위의 채널 ID만",
      channelSaveBtn: "연결",
      scTitle: "대화 이름",
      scTitleExample: "출시 질문 모음",
      scThread: "스레드 ID",
      scThreadTip: "이 대화에서 올리는 글이 이 스레드로 갑니다. 비우면 채널로 갑니다.",
      scThreadErr: "스레드 ID는 숫자로만 되어 있습니다. 예: {name}",
      createSessionSubmit: "대화 열기"
    }
  };
  Object.assign(I18N.en, LIST_I18N.en);
  Object.assign(I18N.ko, LIST_I18N.ko);

  const STORAGE_PLACE_KEY = "jeo_ui_place";
  const STORAGE_SEEN_KEY = "jeo_ui_seen";
  const SEEN_MAX = 200;

  /* --- Which conversation is which ---
     bot:<slug>        the first conversation with a bot
     sess-...          another conversation, also the one with the bot of a channel
     room:<id>         a group
     channel:<name>    a channel you have not written to yet
     new:<slug>        a new conversation, before its first message */
  function chatKey(kind, id) {
    return kind + ":" + safeStr(id);
  }

  function currentChatKey() {
    if (state.newChat) return state.newChat.channel ? chatKey("channel", state.newChat.channel) : chatKey("new", state.newChat.bot);
    const sess = getActiveSession();
    if (sess) return sess.kind === "room" ? chatKey("room", sess.room_id) : String(sess.id);
    if (state.activeRoomDetail) return chatKey("room", state.activeRoomDetail.room.id);
    if (state.roomDetailLoadingId) return chatKey("room", state.roomDetailLoadingId);
    return state.selectedBot ? chatKey("bot", state.selectedBot) : "";
  }

  /* The stored conversation of a group: the open one, which may be archived, or the one that is in use. */
  function sessionOfRoom(roomId) {
    const mine = function (s) { return s && s.kind === "room" && String(s.room_id) === String(roomId); };
    const open = getActiveSession();
    return mine(open) ? open : state.sessions.find(function (s) { return mine(s) && s.status !== "archived"; }) || null;
  }

  /* Name, faces and kind of a chat, or null when it is gone. `row`: its place in the list. */
  function chatInfo(key) {
    const at = safeStr(key).indexOf(":");
    const kind = at < 0 ? "" : key.slice(0, at);
    const id = at < 0 ? key : key.slice(at + 1);
    if (kind === "room") {
      const room = getRoomById(id);
      return room ? { key: key, row: key, kind: "room", name: safeStr(room.name), title: "", faces: room.members, bot: "", room: room, session: sessionOfRoom(id), channel: null } : null;
    }
    const sess = kind ? null : getSessionById(id);
    if (kind === "channel" || (sess && sess.channel_name)) {
      const name = kind ? id : sess.channel_name;
      const channel = findChannel(name);
      if (!channel && !sess) return null;
      return {
        key: key, row: channel ? chatKey("channel", name) : rowOfSession(sess), kind: "channel", name: channelTitle(channel ? channel.kind : sess.kind, name),
        title: sess && sess.external_thread_id ? safeStr(sess.title) : "", faces: [], bot: safeStr((sess && sess.bot_slug) || channel.bot_slug), room: null, session: sess, channel: channel
      };
    }
    const slug = sess ? sess.bot_slug : id;
    const bot = findBot(slug);
    if (!bot || (!sess && !kind)) return null;
    return { key: key, row: chatKey("bot", slug), kind: "bot", name: botName(slug), title: sess ? safeStr(sess.title) : "", faces: [slug], bot: slug, room: null, session: sess, channel: null };
  }

  /* Nobody can write in a conversation that is paused. */
  function isChatPaused(key) {
    const chat = chatInfo(key);
    return Boolean(chat && chat.session && chat.session.status === "paused");
  }

  function channelTitle(kind, name) {
    return kindLabel(kind) + " #" + safeStr(name);
  }

  /* The conversation of a task or of a run of the team, or "" when that conversation is gone. */
  function chatOf(item) {
    if (!item.session_id) return chatKey("bot", item.bot_slug || item.host_slug);
    const sess = getSessionById(item.session_id);
    if (!sess) return "";
    return sess.kind === "room" ? chatKey("room", sess.room_id) : String(sess.id);
  }

  /* The only door to a conversation. `messageId`: show this message ("turn:12" or "run:..."). */
  function openChat(key, messageId) {
    const at = safeStr(key).indexOf(":");
    const kind = at < 0 ? "" : key.slice(0, at);
    const id = at < 0 ? key : key.slice(at + 1);
    const known = kind === "channel" ? channelSession(id) : null;
    if (kind === "new") startNewChat(id);
    else if (kind === "channel" && !known) startChannelChat(id);
    else if (kind === "room") {
      const sess = sessionOfRoom(id);
      if (sess && sess.status !== "archived") openSessionInChat(sess.id);
      else openRoomInChat(id);
    } else if (kind === "bot") {
      // What was chosen as an answer belongs to the other conversation, also when it is one with the same bot.
      if (currentChatKey() !== key) {
        state.replyParentId = null;
        state.parentCleared = false;
        state.parentClearedAfterId = 0;
        closeCustomPinned();
      }
      state.newChat = null;
      state.selectedSessionId = null;
      leaveRoom();
      switchBot(id, false);
      showChat();
    } else openSessionInChat(known ? known.id : id);
    keepPlace();
    markDirty({ sidebar: true, topbar: true, chat: true, forceScrollThread: true });
    showChat(function () {
      flushRender();
      if (messageId) showMessage(messageId);
      else if (!isNarrow()) dom.promptInput.focus();
    });
  }

  function showMessage(id) {
    const node = Array.from(dom.threadList.children).find(function (turn) { return turn.getAttribute("data-node-key") === id; });
    // Without a card to go to, the focus must not get lost.
    const card = node && node.querySelector(".confirm-card, .team-run");
    const spot = card || node;
    // Of a card that is higher than the window its beginning must be seen: there stands what it is about.
    if (spot) spot.scrollIntoView({ block: spot.offsetHeight > dom.threadScroll.clientHeight ? "start" : "center" });
    (card || (isNarrow() ? dom.chatNameBtn : dom.promptInput)).focus({ preventScroll: true });
  }

  /* --- The last place --- */
  function keepPlace() {
    const key = currentChatKey();
    if (state.authenticated && key && key.indexOf("new:") !== 0) safeStorageSet(STORAGE_PLACE_KEY, JSON.stringify({ key: key }));
  }

  // Before the last place is open, some other chat stands there for a moment. Nobody has seen that one.
  let isPlaceKnown = false;

  /* After signing in: the chat of last time, else the bot that leads the team, else the first bot. */
  async function openLastPlace() {
    let key = "";
    isPlaceKnown = false;
    listFilter = "all";
    try { key = safeStr(JSON.parse(safeStorageGet(STORAGE_PLACE_KEY) || "{}").key); } catch (_err) { key = ""; }
    const before = currentChatKey();
    // The first answer of the server only has the bots. Groups, channels and stored conversations, and
    // who leads the team, come with this one. Without it a bot can be opened all the same.
    if (key.indexOf("bot:") !== 0 || !chatInfo(key)) await loadOrch().catch(function () {});
    isPlaceKnown = true;
    // Meanwhile the owner may have opened something.
    if (!state.authenticated || currentChatKey() !== before || state.page) return;
    const first = teamHostSlug() || (state.bots[0] || {}).slug;
    if (key && chatInfo(key)) openChat(key);
    else if (first) openChat(chatKey("bot", first));
  }

  /* --- What the list knows about the messages --- */
  function newestFirst(a, b) {
    return a.at === b.at ? 0 : (a.at > b.at ? -1 : 1);
  }

  /* The same for stored conversations. */
  function lastUsedFirst(a, b) {
    return a.updated_at === b.updated_at ? 0 : (a.updated_at > b.updated_at ? -1 : 1);
  }

  /* One line without the signs of Markdown. */
  function plainLine(text) {
    return safeStr(text).replace(/```\w*|\*\*|`/g, "").replace(/^\s*(?:#+|[-*>])\s+/gm, "").replace(/\s+/g, " ").trim();
  }

  /* What a row shows of a long answer. */
  function firstLine(text) {
    return isTestLine(safeStr(text)) ? t("testDone") : plainLine(safeStr(text).slice(0, 400));
  }

  /* The loaded messages of all conversations with a bot, newest first. `id` is the one of
     showMessage(), `row` the place in the list, "" for a conversation that is not in it. */
  function loadedMessages() {
    const place = function (item) {
      const sess = item.session_id ? getSessionById(item.session_id) : null;
      if (!sess) return item.session_id ? "" : chatKey("bot", item.bot_slug || item.host_slug);
      return sess.status === "archived" ? "" : rowOfSession(sess);
    };
    const tasks = Array.from(state.tasksById.values()).filter(function (task) { return !isTeamTask(task); }).map(function (task) {
      return {
        at: safeStr(task.updated_at || task.created_at), key: chatOf(task), row: place(task), id: "turn:" + task.id,
        asked: safeStr(task.prompt || task.title), said: isTestLine(safeStr(task.result_text), task.bot_slug) ? t("testDone") : safeStr(task.result_text),
        works: task.state === "running" || task.state === "queued", isAnswer: task.state === "done" || task.state === "failed"
      };
    });
    const runs = teamRunList().map(function (run) {
      return {
        at: safeStr(run.updated_at || run.created_at), key: chatOf(run), row: place(run), id: "run:" + run.id,
        asked: safeStr(run.request), said: safeStr(run.result), works: isRunOpen(run) && !isTeamQuestion(run), isAnswer: !isRunOpen(run)
      };
    });
    return tasks.concat(runs).sort(newestFirst);
  }

  /* --- Which answers were seen ---
     For each conversation the time of the newest message when it was last open in front of the owner.
     Under "" stands the time before which everything counts as seen. */
  function readSeen() {
    try {
      const seen = JSON.parse(safeStorageGet(STORAGE_SEEN_KEY) || "null");
      return seen && typeof seen === "object" ? seen : null;
    } catch (_err) {
      return null;
    }
  }

  function writeSeen(seen) {
    const keys = Object.keys(seen).filter(Boolean).sort(function (a, b) { return seen[a] < seen[b] ? -1 : 1; });
    // The oldest ones make room. What is older than they are counts as seen.
    keys.splice(0, Math.max(0, keys.length - SEEN_MAX + 1)).forEach(function (key) {
      if (seen[key] > seen[""]) seen[""] = seen[key];
      delete seen[key];
    });
    safeStorageSet(STORAGE_SEEN_KEY, JSON.stringify(seen));
  }

  /* `news`: [{key, at}] of all answers. Returns (key, at) => was it seen? */
  function trackSeen(news, isChatShown) {
    const newestAt = function (items) { return items.reduce(function (at, item) { return item.at > at ? item.at : at; }, ""); };
    let seen = readSeen();
    // The first time on this device nothing is new.
    if (!seen && (!state.hasTasksSnapshot || !teamUi.live)) return function () { return true; };
    const here = currentChatKey();
    const at = isChatShown ? newestAt(news.filter(function (item) { return item.key === here; })) : "";
    if (!seen || at > safeStr(seen[here] || seen[""])) {
      seen = seen || { "": newestAt(news) };
      if (at > seen[""]) seen[here] = at;
      writeSeen(seen);
    }
    return function (key, time) { return time <= safeStr(seen[""]) || time <= safeStr(seen[key]); };
  }

  /* Is the open conversation in front of the owner? On a phone the list covers it. */
  function isChatInSight() {
    return isPlaceKnown && document.visibilityState !== "hidden" && !(isNarrow() && state.drawerOpen);
  }

  /* --- Rows --- */
  function chatRows(messages, isSeen) {
    const waits = waitingItems();
    const host = teamHostSlug();
    // An archived conversation is not in the list, and neither is its question. Page "activity" has it.
    const rowOf = waits.map(function (item) {
      const info = item.key ? chatInfo(item.key) : null;
      return !info || (info.session && info.session.status === "archived") ? "" : info.row;
    });
    const waitsIn = function (row) { return waits.filter(function (_item, i) { return rowOf[i] === row; }); };
    const mineOf = function (row) { return messages.filter(function (item) { return item.row === row; }); };
    const isNews = function (item) { return item.isAnswer && !isSeen(item.key, item.at); };
    const bots = state.bots.map(function (bot) {
      const key = chatKey("bot", bot.slug);
      const mine = waitsIn(key);
      const said = mineOf(key);
      const last = said[0];
      const news = said.find(isNews);
      const works = said.some(function (item) { return item.works; });
      const latest = sessionsOfBot(bot.slug)[0];
      const go = mine[0] || news || last;
      const open = (go && go.key) || key;
      return {
        key: key, kind: "bot", name: botName(bot.slug), faces: [bot.slug], waits: mine.length, isNew: Boolean(news),
        text: mine.length > 0 ? mine[0].title : (works ? t("rowWorking") : (last ? firstLine(last.said || last.asked) : (latest ? latest.title : botDescription(bot)))),
        time: last ? last.at : (latest ? latest.updated_at : ""),
        tag: bot.slug === host ? t("rowLeads") : "", paused: Boolean(bot.paused) || isChatPaused(open), works: works,
        more: bot.slug, open: open
      };
    });
    const rooms = state.rooms.map(function (room) {
      const key = chatKey("room", room.id);
      const mine = waitsIn(key);
      const last = room.last_message;
      const members = (room.members || []).map(botName).join(", ");
      const byBot = Boolean(last) && ["human", "owner", "user"].indexOf(last.sender) < 0;
      const works = room.active_handoff_count > 0;
      return {
        key: key, kind: "room", name: safeStr(room.name), faces: room.members || [], waits: mine.length, tag: "", paused: isChatPaused(key), works: works,
        isNew: byBot && !isSeen(key, last.created_at),
        text: mine.length > 0 ? mine[0].title : (works ? t("rowWorking") : (last ? (byBot ? botName(last.sender) + ": " : "") + firstLine(last.text) : members)),
        time: last ? last.created_at : "", more: members, open: key
      };
    });
    const channels = state.channels.map(function (ch) {
      const key = chatKey("channel", ch.name);
      const mine = waitsIn(key);
      const said = mineOf(key);
      const last = said[0];
      const event = ch.recent_events.length > 0 ? safeStr(ch.recent_events[0].created_at) : "";
      const works = said.some(function (item) { return item.works; });
      const word = channelWord(ch);
      const open = (mine[0] && mine[0].key) || (last && last.key) || key;
      const stored = channelSession(ch.name);
      return {
        key: key, kind: ch.kind, name: channelTitle(ch.kind, ch.name), faces: [], waits: mine.length, tag: "",
        paused: isChatPaused(open === key && stored ? String(stored.id) : open),
        isNew: said.some(isNews), works: works && !word.isBad,
        text: word.isBad ? word.text : (mine.length > 0 ? mine[0].title : (works ? t("rowWorking") : (last ? firstLine(last.said || last.asked) : word.text))),
        time: last && last.at > event ? last.at : event, more: botName(ch.bot_slug), open: open
      };
    });
    return bots.concat(rooms, channels).sort(function (a, b) {
      if ((a.waits > 0) !== (b.waits > 0)) return a.waits > 0 ? -1 : 1;
      if (a.time !== b.time) return a.time > b.time ? -1 : 1;
      // Before any message the bot that leads the team is the one to start with.
      if (Boolean(a.tag) !== Boolean(b.tag)) return a.tag ? -1 : 1;
      return a.name.localeCompare(b.name);
    });
  }

  /* What a channel is doing, in one short line. */
  function channelWord(ch) {
    if (ch.problems.length > 0) return { isBad: true, text: t("rowCannot") };
    if (!isChannelConnected(ch)) return { isBad: true, text: t("rowOff") };
    return { isBad: false, text: t(ch.listener && ch.listener.running ? "rowListens" : "rowSilent") };
  }

  /* Today the time, else the day. */
  function rowTime(raw) {
    const date = new Date(raw);
    if (!raw || Number.isNaN(date.getTime())) return "";
    const lang = state.lang === "ko" ? "ko-KR" : "en-GB";
    if (date.toDateString() === new Date().toDateString()) return date.toLocaleTimeString(lang, { hour: "2-digit", minute: "2-digit", hour12: false });
    return date.toLocaleDateString(lang, { day: "numeric", month: "short" });
  }

  function makeRowFace(row) {
    const box = el("span", "chat-row-face" + (row.faces.length > 1 ? " is-group" : ""));
    if (row.kind === "bot") box.appendChild(makeBotAvatar(row.faces[0], ""));
    else if (row.kind === "room") row.faces.slice(0, 2).forEach(function (slug) { box.appendChild(makeBotAvatar(slug, "")); });
    else {
      const mark = el("span", "chat-mark is-" + row.kind);
      mark.appendChild(makeSvgIcon("channels", ""));
      box.appendChild(mark);
    }
    box.setAttribute("aria-hidden", "true");
    return box;
  }

  /* A row of the list and of page "earlier": face, name, time, and a line below. */
  function makeChatButton(row, onClick) {
    const button = makeButton("chat:" + row.key, "", "", onClick);
    const isNew = row.isNew && !row.waits;
    button.className = "chat-row" + (row.isOpen ? " is-open" : "") + (row.waits > 0 ? " is-waiting" : "") + (isNew ? " is-new" : "");
    if (row.isOpen) button.setAttribute("aria-current", "true");
    button.setAttribute("aria-label", [
      row.name, row.kind === "room" ? t("rowGroup") : "", row.tag, row.paused ? t("rowPaused") : "",
      row.waits > 0 ? tf("rowWaits", { n: row.waits }) : "", isNew ? t("rowNew") : "", truncate(row.text, 80), row.clock
    ].filter(Boolean).join(", "));
    button.appendChild(makeRowFace(row));
    const main = el("span", "chat-row-main");
    const top = el("span", "chat-row-top");
    top.appendChild(el("strong", "chat-row-name", row.name));
    if (row.tag) top.appendChild(el("span", "chat-row-tag", row.tag));
    if (row.paused) top.appendChild(el("span", "chat-row-tag is-paused", t("rowPaused")));
    top.appendChild(el("span", "chat-row-time", row.clock));
    main.appendChild(top);
    const under = el("span", "chat-row-under");
    under.appendChild(el("span", "chat-row-text" + (row.works && !row.waits ? " is-working" : ""), truncate(row.text, 120)));
    if (row.waits > 0) under.appendChild(el("span", "chat-row-count", String(row.waits)));
    else if (isNew) under.appendChild(el("span", "chat-row-dot"));
    main.appendChild(under);
    button.appendChild(main);
    return button;
  }

  function buildChatRow(row) {
    const item = el("li", "chat-row-item");
    item.appendChild(makeChatButton(row, function () { openRow(row); }));
    return item;
  }

  /* The open conversation of a bot stays open, unless it is archived or another one has a question or a
     new answer. */
  function openRow(row) {
    if (row.message) { openChat(row.open, row.message); return; }
    const here = chatInfo(currentChatKey());
    const stays = here && here.row === row.key && !row.waits && !row.isNew && !(here.session && here.session.status === "archived");
    openChat(stays ? currentChatKey() : row.open);
  }

  /* --- Search and the kinds of chats --- */
  const LIST_FILTERS = [["all", "listAll"], ["bots", "listBots"], ["groups", "listGroups"], ["channels", "listChannels"], ["archived", "listArchived"]];
  let listFilter = "all";

  /* The row of one stored conversation: with whom it is, and below that its title, or `text` that was found
     in it. */
  function sessionRow(s, text) {
    const room = s.kind === "room" ? getRoomById(s.room_id) : null;
    const isBot = s.kind === "direct" || (s.kind === "room" && !room);
    const title = safeStr(s.title);
    let name = botName(s.bot_slug);
    let about = title;
    // A group or a channel and its conversation mostly have the same name.
    if (room) {
      name = safeStr(room.name);
      if (name === title) about = t("rowGroup");
    } else if (s.kind === "room") {
      // The conversation stays when its group was removed.
      name = title;
      about = t("rowGroupGone");
    } else if (s.channel_name) {
      name = channelTitle(s.kind, s.channel_name);
      if (s.channel_name === title) about = t("aboutMain");
    }
    return {
      key: "in:" + s.id, kind: isBot ? "bot" : s.kind, name: name, faces: room ? room.members : (isBot ? [s.bot_slug] : []),
      text: text || about, time: s.updated_at, open: String(s.id), paused: s.status === "paused"
    };
  }

  const HANGUL_FIRST = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
  const HANGUL_LAST = " ㄱ ㄲ ㄱㅅ ㄴ ㄴㅈ ㄴㅎ ㄷ ㄹ ㄹㄱ ㄹㅁ ㄹㅂ ㄹㅅ ㄹㅌ ㄹㅍ ㄹㅎ ㅁ ㅂ ㅂㅅ ㅅ ㅆ ㅇ ㅈ ㅊ ㅋ ㅌ ㅍ ㅎ".split(" ");
  // ㅗ, ㅜ and ㅡ, and the last vowel that each of them can become.
  const HANGUL_VOWELS = { 8: 11, 13: 16, 18: 19 };

  /* All that the last letter of a search can still become while a Korean syllable is typed: ㅁ finds 미나,
     미 finds 민지, and 민, on the way to 미나, still finds 미나. Returns a part of a RegExp, "" for others. */
  function openEnd(letter) {
    const from = function (code, count) { return "[" + String.fromCharCode(code) + "-" + String.fromCharCode(code + count - 1) + "]"; };
    const startsWith = function (first) { return from(0xAC00 + HANGUL_FIRST.indexOf(first) * 588, 588); };
    if (HANGUL_FIRST.indexOf(letter) >= 0) return "(?:" + letter + "|" + startsWith(letter) + ")";
    const place = letter.charCodeAt(0) - 0xAC00;
    if (!(place >= 0 && place < 11172)) return "";
    const last = place % 28;
    const open = letter.charCodeAt(0) - last;
    if (last === 0) {
      const vowel = Math.floor(place / 28) % 21;
      return from(open, ((HANGUL_VOWELS[vowel] || vowel) - vowel + 1) * 28);
    }
    const parts = HANGUL_LAST[last];
    const more = HANGUL_LAST.map(function (word, i) { return word.indexOf(parts) === 0 ? String.fromCharCode(open + i) : ""; }).join("");
    const before = String.fromCharCode(open + HANGUL_LAST.indexOf(parts.slice(0, -1)));
    return "(?:[" + more + "]|" + before + startsWith(parts.slice(-1)) + ")";
  }

  /* The words of a search as a RegExp. */
  function searchRule(query) {
    const text = query.normalize("NFC");
    const plain = function (words) { return words.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"); };
    const end = openEnd(text.slice(-1));
    return new RegExp(end ? plain(text.slice(0, -1)) + end : plain(text), "i");
  }

  /* The words around the place where it was found. */
  function foundPiece(text, rule) {
    const at = text.search(rule);
    if (at < 0) return "";
    const from = at > 18 ? text.indexOf(" ", at - 18) + 1 : 0;
    return (from > 0 && from <= at ? "…" : "") + text.slice(from <= at ? from : at);
  }

  /* Conversations with a hit in their title or in a loaded message, each with its newest hit. */
  function foundRows(rule, messages) {
    const hits = new Map();
    messages.forEach(function (item) {
      const piece = foundPiece(plainLine(item.said), rule) || foundPiece(plainLine(item.asked), rule);
      if (piece && item.row && item.key && !hits.has(item.key)) hits.set(item.key, { piece: piece, item: item });
    });
    const rows = [];
    state.sessions.forEach(function (s) {
      const hit = hits.get(String(s.id));
      if (s.status === "archived" || s.kind === "room" || (!hit && !rule.test(safeStr(s.title)))) return;
      rows.push(Object.assign(sessionRow(s, hit ? hit.piece : ""), hit ? { message: hit.item.id, time: hit.item.at } : {}));
    });
    state.bots.forEach(function (bot) {
      const key = chatKey("bot", bot.slug);
      const hit = hits.get(key);
      if (hit) rows.push({ key: "in:" + key, kind: "bot", name: botName(bot.slug), faces: [bot.slug], text: hit.piece, time: hit.item.at, open: key, message: hit.item.id });
    });
    return rows.sort(function (a, b) { return newestFirst({ at: a.time }, { at: b.time }); }).slice(0, 40);
  }

  /* A group is found by its name, its bots, its title and the messages that are loaded. */
  function foundInGroup(row, rule) {
    const detail = state.activeRoomDetail;
    const said = detail && chatKey("room", detail.room.id) === row.key && Array.isArray(detail.messages) ? detail.messages : [];
    const sess = sessionOfRoom(row.key.slice(5));
    const texts = said.map(function (m) { return plainLine(m.text); }).reverse().concat(row.text, sess ? safeStr(sess.title) : "");
    const text = texts.find(function (words) { return rule.test(words); });
    return text ? foundPiece(text, rule) : "";
  }

  function kindOfRow(row) {
    return row.kind === "bot" ? "bots" : (row.kind === "room" ? "groups" : "channels");
  }

  /* What the list shows for the search and the chosen kind. */
  function rowsToShow(all, messages, query) {
    const rule = query ? searchRule(query) : null;
    const has = function (words) { return !rule || rule.test(words); };
    if (listFilter === "archived") {
      return storedArchive().map(function (s) { return sessionRow(s, ""); }).filter(function (row) { return has(row.name + " " + row.text); });
    }
    let rows = all;
    if (query) {
      rows = all.filter(function (row) { return has(row.name + " " + row.more); });
      all.forEach(function (row) {
        const piece = row.kind === "room" && rows.indexOf(row) < 0 ? foundInGroup(row, rule) : "";
        if (piece) rows.push(Object.assign({}, row, { text: piece }));
      });
      rows = rows.concat(foundRows(rule, messages));
    }
    return listFilter === "all" ? rows : rows.filter(function (row) { return kindOfRow(row) === listFilter; });
  }

  /* The kinds appear with the search, and stay as long as one of them is chosen. */
  function renderListFilters(query) {
    const active = document.activeElement;
    const isUsed = active === dom.listSearch || dom.listFilters.contains(active) || Boolean(state.pressedTarget && dom.listFilters.contains(state.pressedTarget));
    dom.listFilters.hidden = !query && listFilter === "all" && !isUsed;
    dom.listFilters.setAttribute("aria-label", t("listShow"));
    reconcileChildren(dom.listFilters, LIST_FILTERS, function (item) { return item[0]; }, function (item) {
      return state.lang + (item[0] === listFilter);
    }, function (item) {
      const button = makeButton("list-filter:" + item[0], "", t(item[1]), function () { chooseListFilter(item[0]); });
      button.className = "filter-tab-btn" + (item[0] === listFilter ? " is-active" : "");
      button.setAttribute("aria-pressed", item[0] === listFilter ? "true" : "false");
      return button;
    });
  }

  function chooseListFilter(name) {
    listFilter = name;
    if (name === "archived") loadArchivedSessions();
    renderChatRows();
  }

  // The keys in the order of the last drawing. It does not change under a finger, the mouse or the keyboard.
  let rowOrder = [];

  function isInUse(rows) {
    const mouse = window.matchMedia("(hover: hover)").matches && rows.querySelector(":hover");
    return Boolean(mouse) || rows.contains(document.activeElement);
  }

  function renderChatRows() {
    // A row that is being pressed must not be replaced, or the click is lost.
    if (isCardHeld(dom.chatRows)) { state.dirty.sidebar = true; return; }
    const here = chatInfo(currentChatKey());
    const query = dom.listSearch.value.trim();
    const messages = loadedMessages();
    const news = messages.filter(function (item) { return item.key; }).concat(state.rooms.filter(function (room) { return room.last_message; }).map(function (room) {
      return { key: chatKey("room", room.id), at: safeStr(room.last_message.created_at) };
    }));
    let rows = rowsToShow(chatRows(messages, trackSeen(news, isChatInSight())), messages, query);
    if (isInUse(dom.chatRows)) {
      const place = function (row) { const at = rowOrder.indexOf(row.key); return at < 0 ? rowOrder.length : at; };
      rows = rows.slice().sort(function (a, b) { return place(a) - place(b); });
    }
    rowOrder = rows.map(function (row) { return row.key; });
    rows.forEach(function (row) {
      row.isOpen = Boolean(here) && (here.row === row.key || (here.session ? String(here.session.id) === row.open : here.key === row.open));
      row.clock = rowTime(row.time);
    });
    const isWhole = !query && listFilter === "all";
    const loading = listFilter === "archived" && !state.archivedSessionsLoaded;
    if (rows.length === 0 && !loading && (!isWhole || state.bots.length === 0)) {
      rows.push({ key: "nobody", faces: [], words: isWhole ? "listNobody" : (query || listFilter !== "archived" ? "listNothing" : "listNoArchived"), canAdd: isWhole && state.isOwner });
    }
    reconcileChildren(dom.chatRows, rows, function (row) { return row.key; }, function (row) {
      return JSON.stringify([state.lang, row, row.faces.map(function (slug) { return (findBot(slug) || {}).avatar; })]);
    }, function (row) { return row.key === "nobody" ? buildEmptyList(row) : buildChatRow(row); });
    dom.listNote.hidden = !query && !loading;
    dom.listNote.textContent = t(loading ? "listLoading" : "listSearchNote");
    renderListFilters(query);
    syncRowStops();
  }

  function buildEmptyList(row) {
    const item = el("li", "chat-list-empty" + (row.canAdd ? " is-start" : ""));
    item.appendChild(makeArt("sleep", 140, 112));
    item.appendChild(el("p", "", t(row.words)));
    if (row.canAdd) item.appendChild(makeButton("list-add-bot", "btn-primary btn-sm", t("addBot"), function () { openPopup("newbot"); }));
    return item;
  }

  /* A picture that only decorates. */
  function makeArt(name, width, height) {
    const img = el("img", "page-art");
    img.src = "/assets/art/" + name + ".webp";
    img.alt = "";
    img.width = width;
    img.height = height;
    img.decoding = "async";
    return img;
  }

  /* Tab stops once in the list: at the row that has the focus, else at the open one. */
  function rowButtons() {
    return Array.from(dom.chatRows.querySelectorAll(".chat-row"));
  }

  function syncRowStops(focused) {
    const rows = rowButtons();
    const active = focused || rows.find(function (row) { return row === document.activeElement; });
    const stop = active || rows.find(function (row) { return row.getAttribute("aria-current") === "true"; }) || rows[0];
    rows.forEach(function (row) { row.tabIndex = row === stop ? 0 : -1; });
  }

  function focusOpenRow() {
    const rows = rowButtons();
    const row = rows.find(function (item) { return item.tabIndex === 0; }) || rows[0];
    (row || dom.listAddBtn).focus();
  }

  function onRowKeys(e) {
    const rows = rowButtons();
    const at = rows.indexOf(document.activeElement);
    if (at < 0) return;
    const next = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: rows.length - 1 }[e.key];
    if (next === undefined) return;
    e.preventDefault();
    const row = rows[Math.min(rows.length - 1, Math.max(0, next))];
    syncRowStops(row);
    row.focus();
  }

  /* From the search the arrow goes on to what it found. */
  function onSearchKeys(e) {
    if (isImeKey(e) || e.key !== "ArrowDown") return;
    const row = rowButtons()[0];
    if (!row) return;
    e.preventDefault();
    syncRowStops(row);
    row.focus();
  }

  /* --- A menu: rows that lead somewhere --- */
  function buildMenu(rows) {
    clearNode(dom.pgMenu);
    rows.forEach(function (row) {
      const button = makeButton(row.action, "", "", row.open);
      button.className = "menu-row";
      button.appendChild(makeSvgIcon(row.icon, ""));
      button.appendChild(el("span", "", row.label));
      dom.pgMenu.appendChild(button);
    });
  }

  PAGES.add = {
    size: "menu", node: "pg-menu", marks: [],
    title: function () { return t("pageAdd"); },
    open: function () {
      const to = function (name) { return function () { openPopup(name); }; };
      buildMenu([{ action: "add-group", icon: "chat", label: t("addGroup"), open: to("newgroup") }].concat(state.isOwner ? [
        { action: "add-bot", icon: "team", label: t("addBot"), open: to("newbot") },
        { action: "add-channel", icon: "channels", label: t("addChannel"), open: to("newchannel") }
      ] : []));
    }
  };

  function bindRows() {
    const later = function () { scheduleRender({ sidebar: true }); };
    bindRovingTablist(dom.sessionsFilterBar);
    dom.listAddBtn.addEventListener("click", function () { openPopup("add", undefined, { from: dom.listAddBtn }); });
    dom.listSearch.addEventListener("input", renderChatRows);
    dom.listSearch.addEventListener("keydown", onSearchKeys);
    [dom.listSearch, dom.listFilters].forEach(function (part) {
      part.addEventListener("focusin", later);
      part.addEventListener("focusout", later);
    });
    dom.chatRows.addEventListener("keydown", onRowKeys);
    dom.chatRows.addEventListener("focusin", function () { syncRowStops(); });
    // Then the rows may take their new places, also the ones on page "earlier".
    [[dom.chatRows, later], [dom.sessionsGrid, function () { if (isPage("earlier")) scheduleRender({ sessions: true }); }]].forEach(function (item) {
      item[0].addEventListener("focusout", item[1]);
      item[0].addEventListener("pointerleave", item[1]);
    });
    // Until now the conversation was in sight. So this comes before the list covers it.
    dom.mobileMenuBtn.addEventListener("click", renderChatRows, true);
    // When the window comes back the conversation is in sight again, and another tab may have shown one.
    document.addEventListener("visibilitychange", later);
    window.addEventListener("storage", function (e) { if (e.key === STORAGE_SEEN_KEY) later(); });
  }
