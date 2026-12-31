  /* --- Page "phone", and the line under the head when something is not normal --- */
  // Of these texts only what is called "...Tip" goes into a bubble, see STAYS_LIKE.
  const PHONE_I18N = {
    en: {
      networkError: "JeoBts did not answer. Try again.",
      phoneNoAnswer: "JeoBts did not answer.",
      phone_not_installed_title: "Tailscale is missing on this computer",
      phone_not_installed_text: "Tailscale connects your own devices privately. Install it here and on your phone, and sign in with the same account on both.",
      phone_not_installed_do: "Get Tailscale",
      phone_too_old_title: "Tailscale is too old",
      phone_too_old_text: "JeoBts needs version 1.52 or newer. This computer has {version}.",
      phone_too_old_do: "Get the new version",
      phone_not_running_title: "Tailscale is not running",
      phone_not_running_text: "Open the Tailscale app on this computer.",
      phone_off_title: "Tailscale is switched off",
      phone_off_text: "Switch it on in the Tailscale menu of this computer.",
      phone_signed_out_title: "Nobody is signed in to Tailscale",
      phone_signed_out_text: "Sign in on this computer. Use the same account on your phone.",
      phone_needs_approval_title: "This computer waits for approval",
      phone_needs_approval_text: "An admin of your Tailscale network has to approve it.",
      phone_needs_approval_do: "Open the list of computers",
      phone_other_user_title: "Another Windows user is using Tailscale",
      phone_other_user_text: "Sign that user out of Tailscale.",
      phone_ready_title: "Use JeoBts on your phone",
      phone_ready_text: "Only devices of your own Tailscale account can open it. Your bots and files stay on this computer.",
      phone_ready_all: "Every device in your Tailscale network can open the sign-in page. Only a device with your code gets in.",
      phone_ready_do: "Connect my phone",
      phone_ready_adopt: "Tailscale already leads to JeoBts at {name}. Nothing changes there, and connected devices stay connected.",
      phone_public_name: "The name {name} becomes public for good, like the name of every secure website. Nobody can open JeoBts with it.",
      phone_public_name_tip: "It goes into the public list Certificate Transparency. If the name tells too much, rename this computer in Tailscale first.",
      phone_https_off_title: "One click at Tailscale is missing",
      phone_https_off_text: "Your network does not allow secure addresses yet. Open the page and agree. You need this only once. You can switch off \"Funnel\" there: JeoBts never uses it.",
      phone_https_off_do: "Open the Tailscale page",
      phone_https_off_tip: "Only an owner or admin of the network can agree.",
      phone_no_permission_title: "Tailscale does not listen to this user",
      phone_no_permission_text: "Run this once on this computer, then try again:",
      phone_no_permission_tip: "After that, this user can manage Tailscale here without a password.",
      phone_no_port_title: "No free port",
      phone_no_port_text: "The ports 443, 8443, 9443 and 10443 are all in use. Free one of them, or type an address yourself.",
      phone_no_port_do: "Other ways",
      phone_other_address_title: "JeoBts already has an address",
      phone_other_address_text: "It is {other}. JeoBts can have only one. If you change it, the devices that use it have to connect again.",
      phone_other_address_do: "Change to Tailscale",
      phone_other_address_keep: "Keep it and show the code",
      phone_fixed_title: "The address was set at the start",
      phone_fixed_text: "JeoBts was started with --public-origin {other}. Start it without that to connect your phone here.",
      phone_working_title: "Making the address…",
      phone_working_text: "This takes a few seconds.",
      phone_stopping_title: "Switching off…",
      phone_phone_missing_title: "Now Tailscale on your phone",
      phone_phone_missing_text: "Scan this code, install Tailscale and sign in with the same account.",
      phone_phone_missing_do: "My phone is ready",
      phone_on_title: "Scan this with your phone",
      phone_connected_title: "{device} is connected",
      phone_connected_do: "Done",
      phone_connected_more: "Connect another device",
      phone_address_changed_title: "This computer has a new name",
      phone_address_changed_text: "It was {old}. Now it is {name}. Your phones have to scan a new code.",
      phone_address_changed_do: "Use the new name",
      phone_account_changed_title: "Tailscale uses another account now",
      phone_account_changed_text: "Phones with the earlier account are refused.",
      phone_account_changed_do: "Use this account",
      phone_port_moved_title: "JeoBts moved to another port",
      phone_port_moved_text: "The address of the phone still leads to port {old_port}.",
      phone_port_moved_do: "Repair",
      phone_other_window_title: "Phones use the other JeoBts window",
      phone_other_window_text: "It runs on port {old_port}. Open it there.",
      phone_other_window_do: "Open it",
      phone_gone_title: "The address was removed from Tailscale",
      phone_gone_text: "Your phones cannot open JeoBts now.",
      phone_gone_do: "Switch it on again",
      phone_funnel_on_title: "This address is open to the whole internet",
      phone_funnel_on_text: "Tailscale Funnel is on for port {port}. JeoBts turns those visitors away. Make the address private:",
      phone_funnel_on_do: "Make it private",
      phone_unsafe_forward_title: "Tailscale hides who is visiting",
      phone_unsafe_forward_text: "Port {port} passes raw data to JeoBts. Visitors then look like this computer. Remove it first:",
      phone_failed_title: "That did not work",
      phone_failed_text: "Tailscale said: \"{message}\"",
      phone_failed_do: "Try again",
      phone_timeout_title: "That did not work",
      phone_timeout_text: "Tailscale did not answer in time.",
      phone_timeout_do: "Try again",
      phoneRunThis: "Run this on this computer:",
      phoneCloseTerminal: "It runs in an open terminal window. Close that window.",
      phoneGoesOn: "This window goes on by itself.",
      phonePortBusy: "Port {busy} belongs to something else on this computer. JeoBts leaves it alone and uses {port}.",
      phoneOffline: "Tailscale is switched off on your phone. Open the Tailscale app there and switch it on.",
      phoneSlow: "Does the page not open? Check that Tailscale is on, on the phone, with the same account. The very first time can take a minute.",
      phoneStops: "JeoBts stops when you close its terminal window.",
      phoneKeepRunning: "Keep it running",
      phoneOnceTip: "The code connects one device, for 5 minutes. After that a new one appears here.",
      phoneStep1: "Tailscale is on, on the phone",
      phoneStep2: "Point the camera at the code",
      phoneType: "or type this on the phone:",
      phoneValid: "valid for {time}, works once",
      phoneCopyLink: "Copy link",
      phoneNewCode: "New code",
      phoneCodeOver: "The last code is over.",
      phoneMakingCode: "Making the code…",
      phoneDevices: "Your devices",
      phoneOther: "Other ways to connect",
      phoneOnlyMe: "Only my Tailscale account",
      phoneOnlyMeTip: "Off: other people of your Tailscale network see the sign-in page. They still need a code.",
      phoneOnlyMeNot: "Tailscale names no account for this computer, so this cannot be switched on.",
      phoneOffDo: "Switch phone access off",
      phoneOffAsk: "Switch off? Your phones are shut out at once.",
      phoneOffYes: "Switch off",
      phoneOffNo: "Keep it on",
      phoneLeft: "The entry in Tailscale was made by hand, so it stays. To remove it:",
      phoneLeftFailed: "Phone access is off, but the entry in Tailscale could not be removed. To remove it:",
      phoneLeftOld: "Phone access is off. An entry under an old name of this computer stays in Tailscale. It leads nowhere now.",
      phoneStillFixed: "The saved phone access is off. But JeoBts was started with --public-origin, so phones can use that address until you end JeoBts. Start it again without that.",
      phoneQrLabel: "QR code with the link for your phone",
      phoneInstallQr: "QR code with the download page of Tailscale",
      phoneNeedsLook: "Needs a look",
      phoneElsewhere: "Phone access is set up on the computer that runs JeoBts, in the window that is open there.",
      phoneErr_name_changed: "This computer has another name in Tailscale now. Look at it and press the button again.",
      phoneErr_address_exists: "JeoBts already has another address. Look at it and choose again.",
      phoneErr_phone_busy: "Phone access is being changed right now. Wait a moment.",
      phoneErr_not_on_local_address: "JeoBts was started with --host for one other address, so Tailscale cannot reach it. Start it without --host.",
      phoneErr_address_fixed: "JeoBts was started with --public-origin, so the address cannot be changed here. Start it without that.",
      phoneErr_only_me_not_possible: "Tailscale names no account for this computer, so this cannot be switched on.",
      phoneErr_phone_access_off: "Phone access is switched off, so there is nothing to change.",
      phoneErr_too_many_connections: "Too many devices are connecting at once. Try again in a few seconds.",
      phoneErr_webhooks_busy: "Too many messages from channels arrive at once. Try again in a few seconds.",
      phoneErr_invalid_hosting_config: "The file hosting.json in the home folder of JeoBts is broken. Nobody gets in from outside until it is repaired.",
      phoneErr_hosting_store_error: "The file hosting.json in the home folder of JeoBts cannot be read or saved.",
      phoneWordPhone: "phone",
      phoneWordDevice: "device",
      phoneConnecting: "Connecting this phone to {name}…",
      phoneConnectingDevice: "Connecting this device to {name}…",
      phoneIosTitle: "Use JeoBts on this {device}",
      phoneIosApp: "Put it on the home screen",
      phoneIosHere: "Just open it here",
      phoneIosTip: "The app on the home screen and Safari have separate sign-ins. That is why you choose first.",
      phoneIosStepsTitle: "Three taps",
      phoneIosStep1: "Tap Share",
      phoneIosStep2: "Choose \"Add to Home Screen\"",
      phoneIosStep3: "Open JeoBts there and tap \"Paste code\"",
      phoneCodeCopied: "The code is copied:",
      phoneCodeHere: "This is the code:",
      phonePaste: "Paste code",
      phoneOrType: "or type it:",
      phonePasteOff: "The code could not be read. Type it here.",
      phoneNotACode: "What was copied last is not a code. Copy the code again, or type it here.",
      phoneMaybeUsed: "The connection was lost. Try this code once more.",
      phoneSoon: "The code is valid for about 5 minutes.",
      phoneNoCode: "No code? On the computer, open \"Use on your phone\" in the list.",
      phoneInstallAsk: "Put JeoBts on the home screen?",
      phoneInstall: "Install",
      phoneInstallNo: "Not now",
      phoneReconnecting: "Connecting again…",
      phoneNoNet: "This phone is offline.",
      phoneNoNetDevice: "This device is offline.",
      phoneNoComputer: "Your computer does not answer. Is it on and awake? Is Tailscale on, on this phone? Is phone access still on there?",
      phoneNoComputerDevice: "Your computer does not answer. Is it on and awake? Is Tailscale on, on this device? Is phone access still on there?",
      phoneNoComputerHere: "JeoBts does not answer. Is it still running on this computer?",
      phoneOtherAccount: "Tailscale on this phone uses another account than your computer. Sign in with the same account there.",
      phoneOtherAccountDevice: "Tailscale on this device uses another account than your computer. Sign in with the same account there.",
      phoneNoJbs: "Your computer is on, but JeoBts is not running there.",
      phoneMaybeSent: "The connection was lost while sending. Look above before you send it again.",
      phoneTryNow: "Try now",
      phoneRemoved: "This phone is not connected any more. Scan a new code on the computer.",
      phoneRemovedDevice: "This device is not connected any more. Scan a new code on the computer, or type it here.",
      navThisPhoneDevice: "This device",
      phoneHere: "This device is a window to your computer. The bots and the files are there.",
      phoneUntil: "Signed in until {date}",
      phoneBadge: "Show the number on the icon",
      phoneBadgeTip: "Shows how many answers wait for you. It changes only while JeoBts is open.",
      phoneBadgeNo: "This device does not allow it. Allow notifications for JeoBts in its settings first.",
      phoneHomeTitle: "How to put it on the home screen",
      phoneHomeAgain: "Open JeoBts there and connect it with a new code from the computer",
      phoneRemoveMe: "Remove this phone",
      phoneRemoveMeDevice: "Remove this device",
      phoneRemoveAsk: "Remove it? You then need a new code from the computer to come back.",
      phoneRemoveYes: "Remove",
      phoneRemoveNo: "Keep it",
      noAiLine: "No AI is connected. The bots cannot answer yet.",
      noAiPhone: "No AI is connected. Connect one on the computer that runs JeoBts.",
      noAiConnect: "Connect an AI",
      onlyWatching: "This page only watches. Nothing starts here.",
      testMode: "Test mode: no AI is asked."
    },
    ko: {
      networkError: "JeoBts가 응답하지 않습니다. 다시 시도하세요.",
      phoneNoAnswer: "JeoBts가 응답하지 않습니다.",
      phone_not_installed_title: "이 컴퓨터에 Tailscale이 없습니다",
      phone_not_installed_text: "Tailscale은 내 기기끼리만 안전하게 이어 주는 앱입니다. 이 컴퓨터와 휴대폰에 설치하고 같은 계정으로 로그인하세요.",
      phone_not_installed_do: "Tailscale 받기",
      phone_too_old_title: "Tailscale 버전이 낮습니다",
      phone_too_old_text: "1.52 이상이 필요합니다. 이 컴퓨터의 버전은 {version}입니다.",
      phone_too_old_do: "새 버전 받기",
      phone_not_running_title: "Tailscale이 실행 중이 아닙니다",
      phone_not_running_text: "이 컴퓨터에서 Tailscale 앱을 여세요.",
      phone_off_title: "Tailscale이 꺼져 있습니다",
      phone_off_text: "이 컴퓨터의 Tailscale 메뉴에서 켜세요.",
      phone_signed_out_title: "Tailscale에 로그인되어 있지 않습니다",
      phone_signed_out_text: "이 컴퓨터에서 로그인하세요. 휴대폰에서도 같은 계정을 쓰세요.",
      phone_needs_approval_title: "이 컴퓨터는 승인을 기다리고 있습니다",
      phone_needs_approval_text: "Tailscale 네트워크의 관리자가 승인해야 합니다.",
      phone_needs_approval_do: "컴퓨터 목록 열기",
      phone_other_user_title: "다른 Windows 사용자가 Tailscale을 쓰고 있습니다",
      phone_other_user_text: "그 사용자를 Tailscale에서 로그아웃하세요.",
      phone_ready_title: "휴대폰에서 JeoBts 쓰기",
      phone_ready_text: "내 Tailscale 계정의 기기에서만 열 수 있습니다. 봇과 파일은 이 컴퓨터에 그대로 있습니다.",
      phone_ready_all: "Tailscale 네트워크의 모든 기기가 로그인 화면을 열 수 있습니다. 코드를 받은 기기만 들어올 수 있습니다.",
      phone_ready_do: "내 휴대폰 연결",
      phone_ready_adopt: "Tailscale이 이미 {name} 주소로 JeoBts에 연결되어 있습니다. 설정은 바뀌지 않고, 연결된 기기도 그대로입니다.",
      phone_public_name: "모든 보안 웹사이트처럼 {name} 이름이 공개되고, 되돌릴 수 없습니다. 이 이름만으로는 아무도 JeoBts를 열 수 없습니다.",
      phone_public_name_tip: "공개 목록인 Certificate Transparency에 기록됩니다. 알리고 싶지 않은 이름이라면 먼저 Tailscale에서 이 컴퓨터의 이름을 바꾸세요.",
      phone_https_off_title: "Tailscale에서 한 번만 허용하면 됩니다",
      phone_https_off_text: "아직 이 네트워크에서 보안 주소를 쓸 수 없습니다. 페이지를 열고 동의하세요. 한 번만 하면 됩니다. 그 페이지의 'Funnel'은 꺼도 됩니다. JeoBts는 쓰지 않습니다.",
      phone_https_off_do: "Tailscale 페이지 열기",
      phone_https_off_tip: "네트워크의 소유자나 관리자만 동의할 수 있습니다.",
      phone_no_permission_title: "이 사용자는 Tailscale을 바꿀 수 없습니다",
      phone_no_permission_text: "이 컴퓨터에서 한 번 실행한 뒤 다시 시도하세요:",
      phone_no_permission_tip: "이후 이 사용자는 비밀번호 없이 이 컴퓨터의 Tailscale을 관리할 수 있습니다.",
      phone_no_port_title: "빈 포트가 없습니다",
      phone_no_port_text: "443, 8443, 9443, 10443번 포트를 모두 쓰고 있습니다. 하나를 비우거나 주소를 직접 입력하세요.",
      phone_no_port_do: "다른 방법",
      phone_other_address_title: "이미 저장된 주소가 있습니다",
      phone_other_address_text: "현재 주소는 {other}입니다. 주소는 하나만 쓸 수 있습니다. 바꾸면 그 주소를 쓰던 기기는 다시 연결해야 합니다.",
      phone_other_address_do: "Tailscale로 바꾸기",
      phone_other_address_keep: "그대로 두고 코드 보기",
      phone_fixed_title: "시작할 때 주소가 정해졌습니다",
      phone_fixed_text: "JeoBts가 --public-origin {other} 옵션으로 시작되었습니다. 휴대폰을 여기서 연결하려면 그 옵션 없이 다시 시작하세요.",
      phone_working_title: "주소를 만드는 중…",
      phone_working_text: "몇 초 걸립니다.",
      phone_stopping_title: "끄는 중…",
      phone_phone_missing_title: "이제 휴대폰에 Tailscale을 설치하세요",
      phone_phone_missing_text: "이 코드를 스캔해 Tailscale을 설치하고 같은 계정으로 로그인하세요.",
      phone_phone_missing_do: "휴대폰 준비 완료",
      phone_on_title: "휴대폰으로 스캔하세요",
      phone_connected_title: "{device} 연결됨",
      phone_connected_do: "완료",
      phone_connected_more: "다른 기기 연결",
      phone_address_changed_title: "이 컴퓨터의 이름이 바뀌었습니다",
      phone_address_changed_text: "이전 이름은 {old}, 지금은 {name}입니다. 휴대폰에서 새 코드를 스캔해야 합니다.",
      phone_address_changed_do: "새 이름 쓰기",
      phone_account_changed_title: "Tailscale 계정이 바뀌었습니다",
      phone_account_changed_text: "이전 계정의 휴대폰은 들어올 수 없습니다.",
      phone_account_changed_do: "이 계정 쓰기",
      phone_port_moved_title: "JeoBts의 포트가 바뀌었습니다",
      phone_port_moved_text: "휴대폰 주소가 아직 {old_port}번 포트로 연결됩니다.",
      phone_port_moved_do: "고치기",
      phone_other_window_title: "휴대폰은 다른 JeoBts 창에 연결됩니다",
      phone_other_window_text: "{old_port}번 포트에서 실행 중입니다. 거기서 여세요.",
      phone_other_window_do: "열기",
      phone_gone_title: "Tailscale에서 주소가 삭제되었습니다",
      phone_gone_text: "지금은 휴대폰에서 JeoBts를 열 수 없습니다.",
      phone_gone_do: "다시 켜기",
      phone_funnel_on_title: "이 주소가 인터넷 전체에 열려 있습니다",
      phone_funnel_on_text: "{port}번 포트에 Tailscale Funnel이 켜져 있습니다. JeoBts는 그런 방문자를 막고 있습니다. 주소를 비공개로 바꾸세요:",
      phone_funnel_on_do: "비공개로 바꾸기",
      phone_unsafe_forward_title: "누가 접속하는지 알 수 없는 설정입니다",
      phone_unsafe_forward_text: "{port}번 포트가 데이터를 그대로 JeoBts에 넘깁니다. 그러면 방문자가 이 컴퓨터로 보입니다. 먼저 삭제하세요:",
      phone_failed_title: "실패했습니다",
      phone_failed_text: "Tailscale의 응답: \"{message}\"",
      phone_failed_do: "다시 시도",
      phone_timeout_title: "실패했습니다",
      phone_timeout_text: "Tailscale이 제때 응답하지 않았습니다.",
      phone_timeout_do: "다시 시도",
      phoneRunThis: "이 컴퓨터에서 실행하세요:",
      phoneCloseTerminal: "열려 있는 터미널 창에서 실행 중입니다. 그 창을 닫으세요.",
      phoneGoesOn: "이 창은 자동으로 이어집니다.",
      phonePortBusy: "{busy}번 포트는 이 컴퓨터의 다른 프로그램이 쓰고 있습니다. JeoBts는 그대로 두고 {port}번을 씁니다.",
      phoneOffline: "휴대폰의 Tailscale이 꺼져 있습니다. 휴대폰에서 Tailscale 앱을 열고 켜세요.",
      phoneSlow: "페이지가 열리지 않나요? 휴대폰에서 Tailscale이 켜져 있고 같은 계정인지 확인하세요. 맨 처음에는 1분쯤 걸릴 수 있습니다.",
      phoneStops: "터미널 창을 닫으면 JeoBts도 꺼집니다.",
      phoneKeepRunning: "계속 켜 두기",
      phoneOnceTip: "코드 하나로 기기 하나를 연결하며 5분 동안 쓸 수 있습니다. 이후에는 새 코드가 여기에 나타납니다.",
      phoneStep1: "휴대폰에서 Tailscale 켜기",
      phoneStep2: "카메라로 코드 비추기",
      phoneType: "또는 휴대폰에 직접 입력:",
      phoneValid: "{time} 동안 유효, 한 번만 사용",
      phoneCopyLink: "링크 복사",
      phoneNewCode: "새 코드",
      phoneCodeOver: "마지막 코드가 만료되었습니다.",
      phoneMakingCode: "코드를 만드는 중…",
      phoneDevices: "내 기기",
      phoneOther: "다른 연결 방법",
      phoneOnlyMe: "내 Tailscale 계정만",
      phoneOnlyMeTip: "끄면 같은 Tailscale 네트워크의 다른 사람도 로그인 화면을 볼 수 있습니다. 들어오려면 여전히 코드가 필요합니다.",
      phoneOnlyMeNot: "Tailscale이 이 컴퓨터의 계정을 알려 주지 않아서 켤 수 없습니다.",
      phoneOffDo: "휴대폰 접속 끄기",
      phoneOffAsk: "끌까요? 휴대폰 접속이 바로 끊깁니다.",
      phoneOffYes: "끄기",
      phoneOffNo: "그대로 두기",
      phoneLeft: "Tailscale 설정은 직접 만든 것이라 그대로 둡니다. 지우려면:",
      phoneLeftFailed: "휴대폰 접속은 꺼졌지만 Tailscale 설정을 지우지 못했습니다. 지우려면:",
      phoneLeftOld: "휴대폰 접속은 꺼졌습니다. 이 컴퓨터의 옛 이름으로 만든 Tailscale 설정은 남아 있지만, 이제 아무 데로도 연결되지 않습니다.",
      phoneStillFixed: "저장된 휴대폰 접속은 껐습니다. 하지만 JeoBts가 --public-origin으로 시작되어, 종료할 때까지 휴대폰이 그 주소를 쓸 수 있습니다. 그 옵션 없이 다시 시작하세요.",
      phoneQrLabel: "휴대폰용 링크가 담긴 QR 코드",
      phoneInstallQr: "Tailscale 다운로드 페이지가 담긴 QR 코드",
      phoneNeedsLook: "확인 필요",
      phoneElsewhere: "휴대폰 접속은 JeoBts가 실행 중인 컴퓨터에 열려 있는 창에서 설정합니다.",
      phoneErr_name_changed: "Tailscale에서 이 컴퓨터의 이름이 바뀌었습니다. 이름을 확인하고 버튼을 다시 누르세요.",
      phoneErr_address_exists: "JeoBts에 이미 다른 주소가 저장되어 있습니다. 확인하고 다시 고르세요.",
      phoneErr_phone_busy: "지금 휴대폰 접속 설정을 바꾸는 중입니다. 잠시 기다려 주세요.",
      phoneErr_not_on_local_address: "JeoBts가 --host로 다른 주소에서 시작되어 Tailscale이 연결할 수 없습니다. --host 없이 다시 시작하세요.",
      phoneErr_address_fixed: "JeoBts가 --public-origin으로 시작되어 여기서 주소를 바꿀 수 없습니다. 그 옵션 없이 다시 시작하세요.",
      phoneErr_only_me_not_possible: "Tailscale이 이 컴퓨터의 계정을 알려 주지 않아서 켤 수 없습니다.",
      phoneErr_phone_access_off: "휴대폰 접속이 꺼져 있어서 바꿀 것이 없습니다.",
      phoneErr_too_many_connections: "한꺼번에 너무 많은 기기가 연결하고 있습니다. 몇 초 뒤에 다시 시도하세요.",
      phoneErr_webhooks_busy: "채널 메시지가 한꺼번에 너무 많이 들어오고 있습니다. 몇 초 뒤에 다시 시도하세요.",
      phoneErr_invalid_hosting_config: "JeoBts 홈 폴더의 hosting.json 파일이 손상되었습니다. 고칠 때까지 외부에서 아무도 들어올 수 없습니다.",
      phoneErr_hosting_store_error: "JeoBts 홈 폴더의 hosting.json 파일을 읽거나 저장할 수 없습니다.",
      phoneWordPhone: "휴대폰",
      phoneWordDevice: "기기",
      phoneConnecting: "이 휴대폰을 {name}에 연결하는 중…",
      phoneConnectingDevice: "이 기기를 {name}에 연결하는 중…",
      phoneIosTitle: "이 {device}에서 JeoBts 쓰기",
      phoneIosApp: "홈 화면에 추가",
      phoneIosHere: "여기서 바로 열기",
      phoneIosTip: "홈 화면의 앱과 Safari는 로그인을 따로 관리합니다. 그래서 먼저 고릅니다.",
      phoneIosStepsTitle: "세 번만 누르면 됩니다",
      phoneIosStep1: "공유를 누르세요",
      phoneIosStep2: "'홈 화면에 추가'를 고르세요",
      phoneIosStep3: "거기서 JeoBts를 열고 '코드 붙여넣기'를 누르세요",
      phoneCodeCopied: "코드를 복사했습니다:",
      phoneCodeHere: "코드는 다음과 같습니다:",
      phonePaste: "코드 붙여넣기",
      phoneOrType: "또는 직접 입력:",
      phonePasteOff: "코드를 읽지 못했습니다. 여기에 직접 입력하세요.",
      phoneNotACode: "마지막으로 복사한 내용은 코드가 아닙니다. 코드를 다시 복사하거나 여기에 직접 입력하세요.",
      phoneMaybeUsed: "연결이 끊겼습니다. 이 코드로 한 번 더 시도하세요.",
      phoneSoon: "코드는 약 5분 동안 쓸 수 있습니다.",
      phoneNoCode: "코드가 없나요? 컴퓨터의 대화 목록에서 '휴대폰에서 쓰기'를 여세요.",
      phoneInstallAsk: "홈 화면에 JeoBts를 추가할까요?",
      phoneInstall: "설치",
      phoneInstallNo: "나중에",
      phoneReconnecting: "다시 연결하는 중…",
      phoneNoNet: "휴대폰이 오프라인입니다.",
      phoneNoNetDevice: "이 기기가 오프라인입니다.",
      phoneNoComputer: "컴퓨터가 응답하지 않습니다. 컴퓨터가 켜져 있나요? 휴대폰의 Tailscale이 켜져 있나요? 컴퓨터에서 휴대폰 접속이 아직 켜져 있나요?",
      phoneNoComputerDevice: "컴퓨터가 응답하지 않습니다. 컴퓨터가 켜져 있나요? 이 기기의 Tailscale이 켜져 있나요? 컴퓨터에서 휴대폰 접속이 아직 켜져 있나요?",
      phoneNoComputerHere: "JeoBts가 응답하지 않습니다. 이 컴퓨터에서 아직 실행 중인가요?",
      phoneOtherAccount: "이 휴대폰의 Tailscale 계정이 컴퓨터와 다릅니다. Tailscale 앱에서 같은 계정으로 로그인하세요.",
      phoneOtherAccountDevice: "이 기기의 Tailscale 계정이 컴퓨터와 다릅니다. Tailscale 앱에서 같은 계정으로 로그인하세요.",
      phoneNoJbs: "컴퓨터는 켜져 있지만 JeoBts가 실행 중이 아닙니다.",
      phoneMaybeSent: "보내는 중에 연결이 끊겼습니다. 다시 보내기 전에 위에서 확인하세요.",
      phoneTryNow: "지금 다시 시도",
      phoneRemoved: "이 휴대폰의 연결이 끝났습니다. 컴퓨터에서 새 코드를 스캔하세요.",
      phoneRemovedDevice: "이 기기의 연결이 끝났습니다. 컴퓨터에서 새 코드를 스캔하거나 여기에 입력하세요.",
      navThisPhoneDevice: "이 기기",
      phoneHere: "이 기기는 컴퓨터를 보여 주는 창입니다. 봇과 파일은 컴퓨터에 있습니다.",
      phoneUntil: "{date}까지 로그인 유지",
      phoneBadge: "아이콘에 숫자 표시",
      phoneBadgeTip: "답을 기다리는 항목의 수를 보여 줍니다. JeoBts가 열려 있을 때만 바뀝니다.",
      phoneBadgeNo: "이 기기에서 허용되지 않았습니다. 먼저 기기 설정에서 JeoBts의 알림을 허용하세요.",
      phoneHomeTitle: "홈 화면에 추가하는 방법",
      phoneHomeAgain: "거기서 JeoBts를 열고 컴퓨터의 새 코드로 연결하세요",
      phoneRemoveMe: "이 휴대폰 제거",
      phoneRemoveMeDevice: "이 기기 제거",
      phoneRemoveAsk: "제거할까요? 다시 들어오려면 컴퓨터의 새 코드가 필요합니다.",
      phoneRemoveYes: "제거",
      phoneRemoveNo: "그대로 두기",
      noAiLine: "연결된 AI가 없습니다. 봇이 아직 답할 수 없습니다.",
      noAiPhone: "연결된 AI가 없습니다. JeoBts가 실행 중인 컴퓨터에서 연결하세요.",
      noAiConnect: "AI 연결하기",
      onlyWatching: "보기 전용입니다. 여기서는 작업이 시작되지 않습니다.",
      testMode: "시험 모드: AI에게 묻지 않습니다."
    }
  };
  Object.assign(I18N.en, PHONE_I18N.en);
  Object.assign(I18N.ko, PHONE_I18N.ko);

  /* A sentence about "this phone" is about "this device" on a tablet or a computer. */
  function deviceKey(key) {
    const isPhone = ["iPhone", "Android"].indexOf(guessDeviceName()) >= 0;
    return !isPhone && PHONE_I18N.en[key + "Device"] ? key + "Device" : key;
  }

  function deviceText(key) {
    return t(deviceKey(key));
  }

  /* --- #connection-line --- */
  // `shown`: a connection that comes back at once is not worth a line.
  const connection = { state: "", shown: false, timer: null };
  const CONNECTION_WAIT_MS = 2000;

  /* "" or "lost", or why: "offline", "no_computer", "no_jbs", "other_account", "refused". "lost" says the
     reason if it is known. Without an argument only the line is drawn again. */
  function setConnection(next) {
    // Before the first question nothing is lost.
    const now = next === "lost" ? (net.since === 0 ? "" : net.why || "lost") : next;
    if (now !== undefined && now !== connection.state) {
      const wait = now === "lost" ? CONNECTION_WAIT_MS - (Date.now() - net.since) : 0;
      const late = wait > 0 && !connection.shown;
      connection.state = now;
      connection.shown = Boolean(now) && !late;
      if (connection.timer !== null) window.clearTimeout(connection.timer);
      connection.timer = now && late ? window.setTimeout(function () {
        connection.timer = null;
        connection.shown = true;
        renderConnectionLine();
      }, wait) : null;
    }
    renderConnectionLine();
    renderInstallAsk();
    markPhoneRow();
  }

  /* What is wrong with the connection, in one sentence. */
  function connectionWords() {
    if (connection.state === "offline") return deviceText("phoneNoNet");
    if (connection.state === "no_computer") return isLocalAddress() ? t("phoneNoComputerHere") : deviceText("phoneNoComputer");
    if (connection.state === "no_jbs") return t("phoneNoJbs");
    if (connection.state === "other_account") return deviceText("phoneOtherAccount");
    if (connection.state === "refused") return net.words;
    return t(state.authenticated ? "phoneReconnecting" : "hostPairWorking");
  }

  /* What is not normal, the most important first: [name, text, button, what the button does]. */
  function connectionNote() {
    if (!state.authenticated) return null;
    if (connection.state && connection.shown) return ["lost", connectionWords(), t("phoneTryNow"), connectNow];
    // Nothing is known before the first answer of the server.
    if (state.lastOrchAt === 0) return null;
    const ex = state.executor || {};
    if (state.agents && !state.providersVaultError && !ex.dry_run && !anAiIsConnected()) {
      return state.isOwner === false ? ["no-ai", t("noAiPhone")] : ["no-ai", t("noAiLine"), t("noAiConnect"), openAiSetup];
    }
    if (!ex.enabled) return ["watching", t("onlyWatching")];
    return ex.dry_run ? ["test", t("testMode")] : null;
  }

  /* On a phone the list and the pages cover the chat, so a lost connection is told there. */
  function placeConnectionLine() {
    const covers = isNarrow() && connection.state && connection.shown;
    const page = state.page && PAGES[state.page].size !== "menu";
    const head = byId(covers && page ? "popup-title" : (covers && state.drawerOpen ? "list-title" : "topbar-title")).closest("header");
    if (head.nextElementSibling !== dom.connectionLine) head.after(dom.connectionLine);
  }

  function renderConnectionLine() {
    // Nothing was loaded yet: the sentence stands in the middle of the empty page.
    if (net.starting && connection.shown && !(signIn.screen === "connecting" && connection.state === "lost")) showSignIn("wait");
    const box = dom.connectionLine;
    const note = connectionNote();
    placeConnectionLine();
    // A question that failed for the same reason has said it already.
    if (note && note[0] === "lost") dropToast(note[1]);
    const sig = note ? note.slice(0, 3).join("|") : "";
    if ((renderedSigs.get(box) || "") === sig) return;
    renderedSigs.set(box, sig);
    const restoreFocus = captureActionFocus(box);
    const had = box.contains(document.activeElement);
    clearNode(box);
    box.hidden = !note;
    if (!note) {
      // The button that brought the connection back is gone: a keyboard goes on at the chat.
      if (had) (isNarrow() ? dom.chatNameBtn : dom.promptInput).focus({ preventScroll: true });
      return;
    }
    box.className = "connection-line is-" + note[0];
    box.appendChild(el("span", "connection-text", note[1]));
    if (note[2]) box.appendChild(makeButton("connection:" + note[0], "btn-ghost btn-sm", note[2], note[3]));
    restoreFocus();
  }

  /* --- Phone access ---
     `data`: the last answer of the server. `here`: the owner sits at this computer, only there it can be
     changed. `busy`: "start" or "stop" is on its way. `replace`: the address that the owner gave up.
     `pair`: the code that is shown, `codes`: how many were made without a press. `known`: the devices
     that were there when the page was opened, `arrived`: the new one. */
  const phoneUi = {
    data: null, here: false, needsLook: false, failed: "", timer: null, clock: null, seq: 0, asking: false, busy: "",
    pressed: false, keep: false, hasPhone: false, pair: null, codes: 0, making: false, fresh: false, known: null,
    arrived: null, askOff: false, left: null, serviceOpen: false, tries: 0, badgeNote: "", body: null, title: null
  };
  const PHONE_PATH = "/api/ui/hosting/phone";
  const PHONE_AGAIN_MS = 3000;
  const PHONE_WAIT_MS = 20000;
  const PHONE_STOP_WAIT_MS = 45000;
  const PHONE_SLOW_S = 45;
  const PAIR_WAIT_MS = 20000;
  const CODES_BY_ITSELF = 4;
  const STORAGE_BADGE_KEY = "jeo_ui_badge";
  const STORAGE_INSTALL_KEY = "jeo_ui_install";
  const PHONE_NEEDS_LOOK = ["funnel_on", "unsafe_forward", "address_changed", "account_changed", "gone"];

  /* Comes with GET /api/ui/state. The field is only there for the owner at this computer. */
  function notePhoneState(payload) {
    phoneUi.here = typeof payload.phone_needs_look === "boolean";
    phoneUi.needsLook = payload.phone_needs_look === true;
    markPhoneRow();
  }

  /* The row in the list says when the owner has to do something about phone access. */
  function markPhoneRow() {
    const row = byId("nav-phone");
    const wants = state.authenticated && state.isOwner && phoneUi.needsLook;
    const text = wants ? t("phoneNeedsLook") : "";
    let mark = row.querySelector(".phone-mark");
    if (!wants) { if (mark) mark.remove(); return; }
    if (!mark) mark = row.appendChild(el("span", "phone-mark"));
    if (mark.textContent !== text) mark.textContent = text;
  }

  function redrawPhone() {
    if (!isPage("phone")) return;
    state.dirty.page = true;
    flushRender();
  }

  function isPhoneWatched() {
    return isPage("phone") && state.authenticated && state.isOwner && phoneUi.here && !document.hidden;
  }

  function openPhonePage() {
    Object.assign(phoneUi, {
      failed: "", pressed: false, keep: false, hasPhone: false, codes: 0, fresh: false, known: null,
      arrived: null, askOff: false, left: null, serviceOpen: false, badgeNote: ""
    });
    hostingUi.revokeAsk = null;
    loadHosting().then(function () {
      phoneUi.fresh = Boolean(hostingUi.data);
      redrawPhone();
    });
    askPhone();
  }

  /* One question at a time, the next one some seconds after the answer. Only while somebody looks. */
  async function askPhone() {
    window.clearTimeout(phoneUi.timer);
    phoneUi.timer = null;
    if (!isPhoneWatched() || phoneUi.busy) return;
    phoneUi.seq += 1;
    phoneUi.asking = true;
    const seq = phoneUi.seq;
    const res = await apiFetch(PHONE_PATH, { limit: PHONE_WAIT_MS });
    // It was asked for before a change of ours, so it may tell the state before that.
    if (seq !== phoneUi.seq) return;
    phoneUi.asking = false;
    if (res.status === 401) { showAuthOverlay(t("hostSignInAgain")); return; }
    if (res.ok) takePhone(res.data);
    else phoneUi.failed = extractErrMsg(res.data, res.status);
    askPhoneLater();
    redrawPhone();
  }

  function askPhoneLater() {
    window.clearTimeout(phoneUi.timer);
    phoneUi.timer = null;
    if (!isPhoneWatched()) return;
    phoneUi.timer = window.setTimeout(askPhone, phoneUi.data && phoneUi.data.state === "working" ? 1000 : PHONE_AGAIN_MS);
  }

  function takePhone(data) {
    const before = phoneUi.data;
    phoneUi.data = data;
    phoneUi.failed = "";
    phoneUi.needsLook = PHONE_NEEDS_LOOK.indexOf(data.state) >= 0;
    markPhoneRow();
    const mark = function (item) { return item ? [item.state, item.url, item.only_me, item.devices, item.newest_device && item.newest_device.id].join("|") : ""; };
    if (before && mark(before) !== mark(data)) loadHosting();
    // The owner has agreed at Tailscale: go on with what was started here.
    if (before && before.state === "https_off" && phoneUi.pressed && ["ready", "other_address"].indexOf(data.state) >= 0) startPhone();
  }

  /* Every button that switches on or repairs. The server gets the name that the owner saw, and the other
     address if there is one: then the owner has agreed to give it up. */
  async function startPhone() {
    const data = phoneUi.data;
    if (phoneUi.busy || !data || !data.name) return;
    phoneUi.seq += 1;
    Object.assign(phoneUi, { busy: "start", asking: false, pressed: true, keep: false, left: null, arrived: null, codes: 0 });
    redrawPhone();
    const body = { name: data.name };
    if (data.other) body.replace = data.other;
    const res = await apiFetch(PHONE_PATH + "/start", { method: "POST", limit: PHONE_WAIT_MS, body: body });
    phoneUi.busy = "";
    if (res.status === 401) { showAuthOverlay(t("hostSignInAgain")); return; }
    if (res.ok) {
      phoneUi.data = res.data;
      askPhoneLater();
    } else {
      showToast(hostingRefusal(res), "error");
      askPhone();
    }
    redrawPhone();
  }

  async function stopPhone() {
    if (phoneUi.busy) return;
    phoneUi.seq += 1;
    Object.assign(phoneUi, { busy: "stop", asking: false, askOff: false, arrived: null, keep: false });
    dropPhoneCode();
    redrawPhone();
    const res = await apiFetch(PHONE_PATH + "/stop", { method: "POST", limit: PHONE_STOP_WAIT_MS, body: {} });
    phoneUi.busy = "";
    if (res.status === 401) { showAuthOverlay(t("hostSignInAgain")); return; }
    if (res.ok) {
      phoneUi.left = res.data.left ? { command: safeStr(res.data.command), failed: Boolean(res.data.message) } : null;
      takePhone(res.data);
      askPhoneLater();
    } else {
      const isFixed = res.data && res.data.error === "address_fixed";
      showToast(isFixed ? t("phoneStillFixed") : hostingRefusal(res), "error");
      askPhone();
    }
    loadHosting();
    redrawPhone();
  }

  async function switchOnlyMe(on) {
    await saveHosting({ phone_only_me: on });
    askPhone();
    redrawPhone();
  }

  function clearPhone() {
    window.clearTimeout(phoneUi.timer);
    phoneUi.timer = null;
    phoneUi.seq += 1;
    Object.assign(phoneUi, { data: null, here: false, needsLook: false, failed: "", asking: false, busy: "", arrived: null, known: null, left: null });
    dropPhoneCode();
    if (phoneUi.body) clearNode(phoneUi.body);
  }

  function dropPhoneCode() {
    phoneUi.pair = null;
  }

  /* --- The code on the page --- */
  /* A device that was not there when the page was opened has just come. */
  function noticeArrival() {
    if (!phoneUi.fresh || !hostingUi.data) return;
    const newest = phoneUi.data && phoneUi.data.newest_device;
    const all = hostingUi.data.devices.concat(newest && !hostingUi.data.devices.some(function (device) { return device.id === newest.id; }) ? [newest] : []);
    if (phoneUi.known === null) {
      phoneUi.known = new Set(all.map(function (device) { return device.id; }));
      // Somebody came with the last code while this page was closed.
      if (phoneUi.pair && all.some(function (device) { return !phoneUi.pair.before.has(device.id); })) dropPhoneCode();
      return;
    }
    const fresh = all.filter(function (device) { return !phoneUi.known.has(device.id); });
    if (fresh.length === 0) return;
    fresh.forEach(function (device) { phoneUi.known.add(device.id); });
    phoneUi.arrived = newest && fresh.some(function (device) { return device.id === newest.id; }) ? newest : fresh[0];
    phoneUi.serviceOpen = false;
    dropPhoneCode();
  }

  /* A code is only made while somebody looks at the page and phones can come in. */
  function tendPhoneCode() {
    const data = phoneUi.data;
    if (phoneUi.pair && data && phoneUi.pair.url.indexOf(safeStr(phoneUi.keep ? data.other : data.url)) !== 0) dropPhoneCode();
    if (phoneView() !== "on" || !isPhoneWatched() || !phoneUi.fresh || phoneUi.making || hostingUi.busy) return;
    if ((phoneUi.pair && secondsLeft(phoneUi.pair) > 0) || phoneUi.codes >= CODES_BY_ITSELF) return;
    makePhoneCode();
  }

  async function makePhoneCode() {
    phoneUi.codes += 1;
    phoneUi.making = true;
    const known = new Set(phoneUi.known || []);
    const pair = await askPairCode();
    phoneUi.making = false;
    // Refused, and said so. Asking again at once would get the same answer.
    if (!pair) phoneUi.codes = CODES_BY_ITSELF;
    if (pair && phoneView() === "on") phoneUi.pair = Object.assign(pair, { before: known, shownAt: Date.now() });
    redrawPhone();
  }

  function newPhoneCode() {
    phoneUi.codes = 0;
    dropPhoneCode();
    phoneUi.arrived = null;
    redrawPhone();
  }

  /* Once a second, while a code is seen. The clock is not read out. */
  function tickPhoneCode() {
    const pair = phoneUi.pair;
    if (!isPage("phone") || !pair) { window.clearInterval(phoneUi.clock); phoneUi.clock = null; return; }
    const left = secondsLeft(pair);
    const clock = byId("phone-clock");
    if (clock) clock.textContent = tf("phoneValid", { time: formatPairLeft(left) });
    if (left === 0 || Math.floor((Date.now() - pair.shownAt) / 1000) === PHONE_SLOW_S) redrawPhone();
  }

  /* --- Drawing the page --- */
  function phoneView() {
    const data = phoneUi.data;
    if (!state.isOwner) return "device";
    if (!phoneUi.here) return "elsewhere";
    if (phoneUi.busy) return phoneUi.busy === "stop" ? "stopping" : "working";
    if (!data) return "loading";
    const isOpen = data.state === "on" || (data.state === "other_address" && phoneUi.keep);
    if (isOpen && phoneUi.arrived) return "connected";
    if (data.state === "on" && data.install_qr && !phoneUi.hasPhone) return "phone_missing";
    return isOpen ? "on" : data.state;
  }

  function withoutScheme(address) {
    return safeStr(address).replace(/^https:\/\//, "");
  }

  function phoneVars() {
    const data = phoneUi.data || {};
    return {
      version: safeStr(data.version), name: safeStr(data.name), old: safeStr(data.old_name), old_port: safeStr(data.old_port),
      other: withoutScheme(data.other), port: safeStr(data.port), busy: safeStr(data.busy_port), message: safeStr(data.message),
      device: phoneUi.arrived ? safeStr(phoneUi.arrived.label) : ""
    };
  }

  function phoneTitle(view, vars) {
    if (view === "device") return ownDevice() ? safeStr(ownDevice().label) : "";
    if (view === "loading") return phoneUi.failed ? "" : t("hostLoading");
    if (view === "elsewhere") return "";
    return tf("phone_" + view + "_title", vars);
  }

  /* A sentence, with an "i" at its end when there is more to say. */
  function phoneLine(key, vars, tip) {
    const text = tf(key, vars || {});
    return tip ? textWithDot("phone-text", text, t("navPhone"), tip) : el("p", "phone-text", text);
  }

  function phoneButton(action, className, key, run) {
    return makeButton(action, className + " phone-do", t(key), run);
  }

  function phoneOutLink(action, key, address) {
    const link = el("a", "btn btn-primary phone-do", t(key));
    link.href = address;
    link.target = "_blank";
    link.rel = "noreferrer";
    link.setAttribute("data-action", action);
    return link;
  }

  /* Which button of which state does what. `start` is the same request for all of them. */
  const PHONE_STARTS = ["ready", "address_changed", "account_changed", "port_moved", "gone", "failed", "timeout"];
  const PHONE_PUBLIC = ["ready", "address_changed", "other_address"];
  const PHONE_ALARMS = ["funnel_on", "unsafe_forward"];

  /* What is still in Tailscale after phone access ended, and the command that takes it away. For an entry
     under an old name of this computer there is none. */
  function addLeft(add) {
    const left = phoneUi.left;
    if (!left) return;
    add("left", left.command, function () {
      const box = el("div", "phone-part");
      const text = left.command ? (left.failed ? "phoneLeftFailed" : "phoneLeft") : "phoneLeftOld";
      box.appendChild(el("p", "phone-text", t(text)));
      if (left.command) box.appendChild(makeHostCommand(left.command));
      return box;
    });
  }

  function phoneStep(view, data, vars, add) {
    // Before the first use. Later the page is about something else.
    if (["not_installed", "not_running", "off", "signed_out", "ready"].indexOf(view) >= 0) add("art", "", function () { return makeArt("phone", 360, 203); });
    addLeft(add);
    // On Linux a command does it; elsewhere there is an app with a menu.
    const runs = ["not_running", "off"].indexOf(view) >= 0 && data.command;
    // An address that Tailscale has already, with devices on it, is taken over without "Only my Tailscale account".
    const forAll = view === "ready" && (!data.only_me_possible || (data.adopt && data.devices > 0));
    const text = runs ? "phoneRunThis" : (forAll ? "phone_ready_all" : "phone_" + view + "_text");
    const said = view === "failed" && !data.message ? "phone_timeout_text" : text;
    const tip = PHONE_I18N.en["phone_" + view + "_tip"] ? "phone_" + view + "_tip" : "";
    add("text", view + said + JSON.stringify(vars), function () { return phoneLine(said, vars, tip); });
    if (data.in_terminal) add("terminal", "", function () { return el("p", "phone-text", t("phoneCloseTerminal")); });
    if (data.command && !phoneUi.left) add("command", data.command, function () { return makeHostCommand(data.command); });
    if (PHONE_PUBLIC.indexOf(view) >= 0 && data.name) {
      if (data.adopt) add("adopt", data.name, function () { return el("p", "phone-text", tf("phone_ready_adopt", vars)); });
      else add("public", data.name, function () { return phoneLine("phone_public_name", vars, "phone_public_name_tip"); });
    }
    addPortNote(data, vars, add);
    if (data.link && PHONE_I18N.en["phone_" + view + "_do"]) add("link", view + data.link, function () { return phoneOutLink("phone:link", "phone_" + view + "_do", data.link); });
    if (view === "no_port") add("start", view, function () { return phoneButton("phone:other", "btn-primary", "phone_no_port_do", openOtherWays); });
    if (view === "no_permission") add("start", view, function () { return phoneButton("phone:start", "btn-primary", "phone_failed_do", startPhone); });
    if (view === "other_address") add("keep", "", function () { return phoneButton("phone:keep", "btn-primary", "phone_other_address_keep", keepAddress); });
    if (view === "other_address" && data.name) add("start", view, function () { return phoneButton("phone:start", "btn-ghost", "phone_other_address_do", startPhone); });
    if (PHONE_STARTS.indexOf(view) >= 0 || (view === "funnel_on" && !data.command && !data.in_terminal)) {
      add("start", view, function () { return phoneButton("phone:start", "btn-primary", "phone_" + view + "_do", startPhone); });
    }
    const waits = ["not_installed", "too_old", "not_running", "off", "signed_out", "needs_approval", "other_user", "https_off"].indexOf(view) >= 0;
    if (waits || (PHONE_ALARMS.indexOf(view) >= 0 && (data.command || data.in_terminal))) add("goes-on", "", function () { return el("p", "form-hint", t("phoneGoesOn")); });
  }

  function addPortNote(data, vars, add) {
    if (data.note === "port_busy") add("port", vars.busy + "|" + vars.port, function () { return el("p", "form-hint", tf("phonePortBusy", vars)); });
  }

  function keepAddress() {
    phoneUi.keep = true;
    redrawPhone();
  }

  function openOtherWays() {
    openPopup("hosting");
  }

  function buildPhoneCode(pair, data) {
    const box = el("div", "code-box");
    const holder = el("div", "code-qr");
    const side = el("div", "code-side");
    box.appendChild(holder);
    box.appendChild(side);
    if (!pair) {
      holder.classList.add("is-empty");
      const waits = phoneUi.making || phoneUi.codes < CODES_BY_ITSELF;
      if (waits || phoneUi.pair) holder.appendChild(el("p", "form-hint", t(waits ? "phoneMakingCode" : "phoneCodeOver")));
      if (!waits) holder.appendChild(makeButton("phone:code", "btn-primary btn-sm", t("phoneNewCode"), newPhoneCode));
    } else if (pair.qr) holder.appendChild(makeQrSvg(pair.qr, "phoneQrLabel"));
    else holder.remove();
    const steps = el("ol", "phone-steps");
    ["phoneStep1", "phoneStep2"].forEach(function (key) { if (key !== "phoneStep1" || !phoneUi.keep) steps.appendChild(el("li", "", t(key))); });
    side.appendChild(steps);
    if (!pair) return box;
    side.appendChild(el("p", "form-hint", t("phoneType")));
    side.appendChild(el("code", "code-link", withoutScheme(phoneUi.keep ? data.other : data.url)));
    const row = el("div", "code-row");
    row.appendChild(el("code", "phone-code", pair.code));
    row.appendChild(makeButton("copy:link", "btn-ghost btn-sm", t("phoneCopyLink"), function () { copyText(pair.url); }));
    side.appendChild(row);
    const valid = el("div", "phone-text form-hint");
    const clock = el("span", "", tf("phoneValid", { time: formatPairLeft(secondsLeft(pair)) }));
    clock.id = "phone-clock";
    valid.appendChild(clock);
    valid.appendChild(infoDot(t("hostPairCodeLabel"), "phoneOnceTip"));
    side.appendChild(valid);
    return box;
  }

  function phoneCodeBlocks(data, vars, add) {
    const pair = phoneUi.pair && secondsLeft(phoneUi.pair) > 0 ? phoneUi.pair : null;
    add("code", [pair ? pair.code : phoneUi.making + "|" + (phoneUi.codes < CODES_BY_ITSELF), phoneUi.keep, data.url].join("|"), function () { return buildPhoneCode(pair, data); });
    const slow = Boolean(pair) && Date.now() - pair.shownAt >= PHONE_SLOW_S * 1000;
    const help = data.phones > 0 && data.phones_online === 0 && !phoneUi.keep ? "phoneOffline" : (slow ? "phoneSlow" : "");
    if (help) add("help", help, function () { return el("p", "alert-banner is-info", t(help)); });
    addPortNote(data, vars, add);
    if (pair && phoneUi.clock === null) phoneUi.clock = window.setInterval(tickPhoneCode, 1000);
  }

  function phoneMissingBlocks(data, vars, add) {
    add("install", "", function () {
      const box = el("div", "code-box");
      const holder = el("div", "code-qr");
      holder.appendChild(makeQrSvg(data.install_qr, "phoneInstallQr"));
      const side = el("div", "code-side");
      side.appendChild(el("p", "phone-text", t("phone_phone_missing_text")));
      side.appendChild(makeButton("phone:ready", "btn-primary", t("phone_phone_missing_do"), function () { phoneUi.hasPhone = true; redrawPhone(); }));
      side.appendChild(el("p", "form-hint", t("phoneGoesOn")));
      box.appendChild(holder);
      box.appendChild(side);
      return box;
    });
    addPortNote(data, vars, add);
  }

  /* The new device stands under its title, and the way out. What else can be done comes after that. */
  function connectedBlocks(data, add) {
    const arrived = phoneUi.arrived;
    const device = (hostingUi.data ? hostingUi.data.devices : []).find(function (item) { return item.id === arrived.id; }) || arrived;
    add("arrived", hostingUi.revokeAsk + JSON.stringify(device), function () { return buildDeviceList([device]); });
    add("done", "", function () { return phoneButton("phone:done", "btn-primary", "phone_connected_do", function () { closePopup(); }); });
    const service = hostingUi.data && hostingUi.data.service;
    add("next", data.running_as_service + "|" + phoneUi.serviceOpen + JSON.stringify(service), function () {
      const list = makeLinkList([makeActRow("phone:more", t("phone_connected_more"), newPhoneCode)]);
      if (data.running_as_service) return list;
      const keep = makeActRow("phone:service", t("phoneKeepRunning"), function () { phoneUi.serviceOpen = !phoneUi.serviceOpen; redrawPhone(); });
      keep.setAttribute("aria-expanded", phoneUi.serviceOpen ? "true" : "false");
      list.appendChild(keep);
      list.appendChild(explain(keep, t("phoneKeepRunning"), "phoneStops"));
      if (phoneUi.serviceOpen) {
        const how = el("div", "phone-part list-part");
        serviceNodes(service).forEach(function (node) { how.appendChild(node); });
        list.appendChild(how);
      }
      return list;
    });
  }

  /* While the state is asked for, the page has the shape that it will most likely have: the code, or the
     first step. So nothing jumps when the answer is here. */
  function loadingBlocks(add) {
    if (!hostingUi.data && !hostingUi.failed) return;
    if (hostingUi.data && hostingUi.data.config.phone) {
      add("code", "loading", function () {
        const box = el("div", "code-box");
        const holder = el("div", "code-qr is-empty");
        holder.appendChild(el("span", "spinner"));
        box.appendChild(holder);
        return box;
      });
      return;
    }
    add("art", "", function () { return makeArt("phone", 360, 203); });
    add("text", "loading", function () { return makeWaitLine(t("hostLoading")); });
  }

  /* "29 Jan", and for today only the time when `clock` is asked for. */
  function phoneDay(raw, clock) {
    const date = new Date(raw);
    if (Number.isNaN(date.getTime())) return safeStr(raw);
    const lang = state.lang === "ko" ? "ko-KR" : "en-GB";
    if (clock && date.toDateString() === new Date().toDateString()) return date.toLocaleTimeString(lang, { hour: "2-digit", minute: "2-digit", hour12: false });
    return date.toLocaleDateString(lang, { day: "numeric", month: "short" });
  }

  function buildDevice(device) {
    const row = el("li", "device-row");
    const info = el("div", "device-info");
    info.appendChild(el("span", "device-name", device.label));
    // Of a device that has just come only the name is known at first.
    info.appendChild(el("span", "form-hint", device.expires_at
      ? tf("hostLastSeen", { time: phoneDay(device.last_seen_at, true) }) + " · " + tf("hostExpires", { date: phoneDay(device.expires_at) }) : t("hostLoading")));
    row.appendChild(info);
    const sure = hostingUi.revokeAsk === device.id;
    const remove = makeButton("device:" + device.id, (sure ? "btn-danger" : "btn-ghost") + " btn-sm", t(sure ? "hostRevokeSure" : "hostRevoke"), function () { revokeDevice(device.id); });
    remove.setAttribute("aria-label", t(sure ? "hostRevokeSure" : "hostRevoke") + ": " + device.label);
    row.appendChild(remove);
    return row;
  }

  function buildDeviceList(devices) {
    const list = el("ul", "device-list");
    devices.forEach(function (device) { list.appendChild(buildDevice(device)); });
    return list;
  }

  /* What stays below every state: who may come in, the devices, the other ways, and "off". */
  function phoneFootBlocks(view, data, add) {
    const hosting = hostingUi.data;
    const isOn = Boolean(hosting && hosting.config.phone) && Boolean(data);
    const devices = hosting ? hosting.devices.filter(function (device) { return view !== "connected" || device.id !== phoneUi.arrived.id; }) : [];
    if (isOn) {
      const locked = !data.only_me && !data.only_me_possible;
      add("only-me", [data.only_me, locked, hostingUi.tries].join("|"), function () {
        return makeSwitch("phone:only-me", t("phoneOnlyMe"), locked ? "phoneOnlyMeNot" : "phoneOnlyMeTip", data.only_me, switchOnlyMe, locked);
      });
    }
    if (devices.length > 0) {
      add("devices", hostingUi.revokeAsk + JSON.stringify(devices), function () { return hostingPart("phoneDevices", [buildDeviceList(devices)]); });
    }
    // Without a free port it is the button of the page.
    if (view !== "no_port") add("other", "", function () { return makeLinkList([makeLinkRow("phone:other", t("phoneOther"), "", openOtherWays)]); });
    if (isOn) add("off", phoneUi.askOff, buildPhoneOff);
  }

  function buildPhoneOff() {
    const box = el("div", "phone-off");
    if (!phoneUi.askOff) {
      box.appendChild(makeButton("phone:off", "btn-ghost btn-sm", t("phoneOffDo"), function () { askPhoneOff(true, "phone:off-no"); }));
      return box;
    }
    box.appendChild(el("p", "phone-text", t("phoneOffAsk")));
    const row = el("div", "phone-actions");
    row.appendChild(makeButton("phone:off-yes", "btn-danger btn-sm", t("phoneOffYes"), stopPhone));
    row.appendChild(makeButton("phone:off-no", "btn-ghost btn-sm", t("phoneOffNo"), function () { askPhoneOff(false, "phone:off"); }));
    box.appendChild(row);
    return box;
  }

  /* `next`: the button that takes the focus. */
  function askPhoneOff(asks, next) {
    phoneUi.askOff = asks;
    redrawPhone();
    focusAction(next, true);
  }

  /* --- "This phone": the page on a device that is connected --- */
  function ownDevice() {
    const data = hostingUi.data;
    return data ? data.devices.find(function (device) { return device.id === data.current_device_id; }) || null : null;
  }

  function canShowBadge() {
    return typeof navigator.setAppBadge === "function" && isInstalled();
  }

  function deviceBlocks(add) {
    const own = ownDevice();
    if (own) add("until", own.expires_at, function () { return el("p", "form-hint", tf("phoneUntil", { date: phoneDay(own.expires_at) })); });
    else if (!hostingUi.data) add("until", hostingUi.failed, function () { return el("p", "form-hint", t(hostingUi.failed ? "hostLoadFailed" : "hostLoading")); });
    add("text", "", function () { return el("p", "phone-text", t("phoneHere")); });
    // A computer shows the number by itself. An iPhone asks for leave first. Android cannot do it.
    if (canShowBadge() && isIos()) {
      add("badge", isBadgeOn() + phoneUi.badgeNote + phoneUi.tries, function () {
        const box = el("div", "phone-part");
        box.appendChild(makeSwitch("phone:badge", t("phoneBadge"), "phoneBadgeTip", isBadgeOn(), switchBadge));
        if (phoneUi.badgeNote) box.appendChild(el("p", "alert-banner is-warn", t(phoneUi.badgeNote)));
        return box;
      });
    }
    if (!isInstalled()) add("home", Boolean(hostingUi.installPrompt), buildHomeHelp);
    if (own) add("remove", hostingUi.revokeAsk === own.id, function () { return buildRemoveMe(own); });
  }

  function buildHomeHelp() {
    const name = guessDeviceName();
    const steps = isIos() ? ["phoneIosStep1", "phoneIosStep2", "phoneHomeAgain"]
      : (name === "Android" ? ["hostGuideAndroid2"] : (name === "Windows" ? ["hostGuideWindows2", "hostGuideWindows3"] : ["hostGuideMac1", "hostGuideMac2"]));
    return hostingPart(isIos() || name === "Android" ? "phoneHomeTitle" : "hostGuide", [
      hostingUi.installPrompt ? makeButton("phone:install", "btn-primary btn-sm", t("phoneInstall"), installApp)
        : (steps.length === 1 ? el("p", "phone-text", t(steps[0])) : makeHomeSteps(steps))
    ]);
  }

  function buildRemoveMe(own) {
    const box = el("div", "phone-off");
    const asks = hostingUi.revokeAsk === own.id;
    if (!asks) {
      box.appendChild(makeButton("phone:remove", "btn-ghost btn-sm", deviceText("phoneRemoveMe"), function () { revokeDevice(own.id); focusAction("phone:remove-no", true); }));
      return box;
    }
    box.appendChild(el("p", "phone-text", t("phoneRemoveAsk")));
    const row = el("div", "phone-actions");
    row.appendChild(makeButton("phone:remove-yes", "btn-danger btn-sm", t("phoneRemoveYes"), function () { revokeDevice(own.id); }));
    row.appendChild(makeButton("phone:remove-no", "btn-ghost btn-sm", t("phoneRemoveNo"), function () {
      hostingUi.revokeAsk = null;
      redrawPhone();
      focusAction("phone:remove", true);
    }));
    box.appendChild(row);
    return box;
  }

  /* --- The number on the app icon: what waits for the owner --- */
  function isBadgeOn() {
    if (!isIos()) return true;
    return safeStorageGet(STORAGE_BADGE_KEY) === "on" && "Notification" in window && Notification.permission === "granted";
  }

  async function switchBadge(on) {
    phoneUi.badgeNote = "";
    let allowed = on;
    if (on) {
      try { allowed = "Notification" in window && await Notification.requestPermission() === "granted"; } catch (_err) { allowed = false; }
      if (!allowed) phoneUi.badgeNote = "phoneBadgeNo";
    }
    safeStorageSet(STORAGE_BADGE_KEY, allowed ? "on" : "off");
    phoneUi.tries += 1;
    syncAppBadge();
    redrawPhone();
  }

  function syncAppBadge() {
    if (!canShowBadge()) return;
    const waiting = state.authenticated && isBadgeOn() ? waitingItems().length : 0;
    const done = waiting > 0 ? navigator.setAppBadge(waiting) : navigator.clearAppBadge();
    if (done && done.catch) done.catch(function () { /* the icon stays as it is */ });
  }

  /* --- Android: "Put JeoBts on the home screen?", once, above the message field --- */
  function renderInstallAsk() {
    const wants = Boolean(hostingUi.installPrompt) && state.authenticated && !state.isOwner && !isInstalled() && safeStorageGet(STORAGE_INSTALL_KEY) !== "no";
    const shown = byId("install-ask");
    const sig = wants ? state.lang : "";
    if ((shown ? renderedSigs.get(shown) : "") === sig) return;
    if (shown) shown.remove();
    if (!wants) return;
    const box = el("div", "install-ask");
    box.id = "install-ask";
    renderedSigs.set(box, sig);
    box.appendChild(el("span", "install-text", t("phoneInstallAsk")));
    box.appendChild(makeButton("install:yes", "btn-primary btn-sm", t("phoneInstall"), installApp));
    const no = makeButton("install:no", "", "", function () {
      safeStorageSet(STORAGE_INSTALL_KEY, "no");
      renderInstallAsk();
      dom.promptInput.focus({ preventScroll: true });
    });
    no.className = "icon-btn";
    no.setAttribute("aria-label", t("phoneInstallNo"));
    no.appendChild(makeSvgIcon("close", ""));
    box.appendChild(no);
    const dock = dom.composerForm.parentNode;
    dock.insertBefore(box, dock.firstChild);
  }

  /* --- Page "phone" --- */
  function renderPhone() {
    const page = dom.pgPhone;
    if (!phoneUi.body) {
      // The title stays the same node, so that a screen reader says what is new and nothing twice.
      phoneUi.title = el("h3", "phone-title");
      phoneUi.title.setAttribute("aria-live", "polite");
      phoneUi.title.tabIndex = -1;
      phoneUi.body = el("div", "phone-body");
      clearNode(page);
      page.appendChild(phoneUi.title);
      page.appendChild(phoneUi.body);
    }
    if (isPhoneWatched() && phoneUi.timer === null && !phoneUi.asking && !phoneUi.busy) askPhone();
    if (state.isOwner && phoneUi.here) { noticeArrival(); tendPhoneCode(); }
    const view = phoneView();
    const data = phoneUi.data;
    const vars = phoneVars();
    const title = phoneTitle(view, vars);
    if (phoneUi.title.textContent !== title) phoneUi.title.textContent = title;
    // The head of the popup says it already.
    const isSaid = view === "ready" || (view === "loading" && !(hostingUi.data && hostingUi.data.config.phone));
    phoneUi.title.className = "phone-title" + (isSaid ? " sr-only" : (PHONE_ALARMS.indexOf(view) >= 0 ? " is-alarm" : ""));
    const blocks = [];
    const add = function (key, sig, build) { blocks.push({ key: key, sig: String(sig), build: build }); };
    if (phoneUi.failed) add("failed", phoneUi.failed, function () { return el("p", "alert-banner is-warn", phoneUi.failed); });
    if (view === "device") deviceBlocks(add);
    else if (view === "elsewhere") add("text", view, function () { return el("p", "phone-text", t("phoneElsewhere")); });
    else if (view === "loading") { if (!phoneUi.failed) loadingBlocks(add); }
    else if (view === "stopping" || view === "working") {
      add("text", view, function () { return makeWaitLine(view === "working" ? t("phone_working_text") : ""); });
    } else if (view === "connected") connectedBlocks(data, add);
    else if (view === "phone_missing") phoneMissingBlocks(data, vars, add);
    else if (view === "on") phoneCodeBlocks(data, vars, add);
    else phoneStep(view, data, vars, add);
    // What stands below waits until it is known what stands above it.
    const waits = ["working", "stopping"].indexOf(view) >= 0 || (view === "loading" && !phoneUi.failed);
    if (state.isOwner && !waits) phoneFootBlocks(view, data, add);
    drawBlocks(phoneUi.body, blocks, title ? phoneUi.title : dom.popupTitle);
  }

  PAGES.phone = {
    size: "page", node: "pg-phone", tip: "tipPhone", marks: [],
    title: function () { return state.isOwner ? t("navPhone") : deviceText("navThisPhone"); },
    open: openPhonePage,
    draw: renderPhone
  };

  /* The row in the list and the key 0 already open the page. */
  function bindPhone() {
    bindConnection();
    document.addEventListener("visibilitychange", function () {
      if (document.hidden) return;
      // The code of a link waited until somebody looks.
      if (signIn.screen === "connecting" && signIn.code && !net.starting) useLinkCode();
      if (isPhoneWatched()) askPhone();
    });
    [dom.pgPhone, hostingUi.section].forEach(function (box) {
      box.addEventListener("focusout", function (e) { if (isEditableElement(e.target)) flushHeldCards(); });
    });
    // The title of the page has the number in it whenever something changes.
    if ("MutationObserver" in window) new MutationObserver(syncAppBadge).observe(document.querySelector("title"), { childList: true });
  }
