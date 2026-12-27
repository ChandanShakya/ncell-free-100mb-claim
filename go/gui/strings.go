package main

// UI strings, English and Nepali. Keep both tables complete: a missing
// Nepali string falls back to English rather than showing blank.
type uiStrings struct {
	Title          string
	Warning        string
	Number         string
	Label          string
	LabelHint      string
	SendOTP        string
	OTPSent        string
	OTP            string
	Verify         string
	DifferentNum   string
	LoggedIn       string
	NotLoggedIn    string
	ClaimedToday   string
	NotClaimed     string
	Claim          string
	Check          string
	ClaimAll       string
	Watch          string
	Working        string
	Accounts       string
	History        string
	Logout         string
	Settings       string
	Quit           string
	AddAccount     string
	Back           string
	Switch         string
	Remove         string
	NoAccounts     string
	NoHistory      string
	LogoutTokens   string
	RemoveAccount  string
	LogoutAll      string
	LoggedOut      string
	AccountRemoved string
	AllDeleted     string
	CloseTitle     string
	CloseBody      string
	KeepBackground string
	Cancel         string
	Remember       string
	ConfirmTitle   string
	DeleteAllBody  string
	AlsoHistory    string
	Delete         string
	RemoveBody     string
	CloseBehavior  string
	AskEveryTime   string
	QuitOnClose    string
	Background     string
	Theme          string
	Auto           string
	Light          string
	Dark           string
	Language       string
	LastCheck      string
	Pack           string
	BackgroundNote string
}

var en = uiStrings{
	Title:          "Ncell Free 100MB Claim",
	Warning:        "Warning: Ncell allows one session per number. Logging in here logs your phone app out. Never share your OTP or tokens.",
	Number:         "Ncell number",
	Label:          "Label (optional)",
	LabelHint:      "Mine / Mom / Dad",
	SendOTP:        "Send OTP",
	OTPSent:        "OTP sent. Enter it below.",
	OTP:            "OTP",
	Verify:         "Verify OTP",
	DifferentNum:   "Use a different number",
	LoggedIn:       "Logged in",
	NotLoggedIn:    "Not logged in",
	ClaimedToday:   "Claimed today ✓",
	NotClaimed:     "Not claimed today",
	Claim:          "Claim 100MB",
	Check:          "Check pack",
	ClaimAll:       "Claim all",
	Watch:          "Auto-claim watch (every 30 min until claimed)",
	Working:        "Working…",
	Accounts:       "Accounts",
	History:        "History",
	Logout:         "Logout",
	Settings:       "Settings",
	Quit:           "Quit",
	AddAccount:     "Add account",
	Back:           "Back",
	Switch:         "Switch",
	Remove:         "Remove",
	NoAccounts:     "No accounts saved.",
	NoHistory:      "No history yet.",
	LogoutTokens:   "Logout (delete tokens)",
	RemoveAccount:  "Remove this account",
	LogoutAll:      "Logout all / delete all saved data",
	LoggedOut:      "Logged out. Tokens deleted.",
	AccountRemoved: "Account removed.",
	AllDeleted:     "All saved accounts and tokens deleted.",
	CloseTitle:     "Close Ncell Claim?",
	CloseBody:      "Keep running in the background and auto-claim watch stays on (checks every 30 minutes until claimed). Relaunch the app to reopen this window; run it with --quit to stop it.",
	KeepBackground: "Keep running in background",
	Cancel:         "Cancel",
	Remember:       "Remember my choice",
	ConfirmTitle:   "Are you sure?",
	DeleteAllBody:  "This deletes every saved account and token and the state file. You will need a fresh OTP login for each number. This cannot be undone.",
	AlsoHistory:    "Also delete claim history",
	Delete:         "Delete",
	RemoveBody:     "This removes the active account and its tokens. You will need a fresh OTP login for this number.",
	CloseBehavior:  "When closing the window",
	AskEveryTime:   "Ask every time",
	QuitOnClose:    "Quit",
	Background:     "Keep in background",
	Theme:          "Theme",
	Auto:           "Auto",
	Light:          "Light",
	Dark:           "Dark",
	Language:       "Language",
	LastCheck:      "Last check",
	Pack:           "Pack",
	BackgroundNote: "Unofficial tool, not affiliated with Ncell. Runs locally; OTP/tokens go only to Ncell. Closing the window asks: quit, keep running in background, or cancel.",
}

var ne = uiStrings{
	Title:          "Ncell निःशुल्क 100MB दाबी",
	Warning:        "चेतावनी: Ncell मा एउटा नम्बरमा एउटा मात्र session हुन्छ। यहाँ login गर्दा फोन app logout हुन्छ। OTP वा token कसैलाई नदिनुहोस्।",
	Number:         "Ncell नम्बर",
	Label:          "Label (ऐच्छिक)",
	LabelHint:      "मेरो / आमा / बुबा",
	SendOTP:        "OTP पठाउनुहोस्",
	OTPSent:        "OTP पठाइयो। तल हाल्नुहोस्।",
	OTP:            "OTP",
	Verify:         "OTP प्रमाणित गर्नुहोस्",
	DifferentNum:   "अर्को नम्बर प्रयोग गर्नुहोस्",
	LoggedIn:       "Login भएको छ",
	NotLoggedIn:    "Login भएको छैन",
	ClaimedToday:   "आज दाबी भइसक्यो ✓",
	NotClaimed:     "आज दाबी भएको छैन",
	Claim:          "100MB दाबी गर्नुहोस्",
	Check:          "प्याक जाँच गर्नुहोस्",
	ClaimAll:       "सबै खातामा दाबी",
	Watch:          "Auto-claim watch (दाबी नभएसम्म हरेक ३० मिनेट)",
	Working:        "काम हुँदैछ…",
	Accounts:       "खाताहरू",
	History:        "इतिहास",
	Logout:         "Logout",
	Settings:       "Settings",
	Quit:           "बन्द गर्नुहोस्",
	AddAccount:     "खाता थप्नुहोस्",
	Back:           "फर्कनुहोस्",
	Switch:         "बदल्नुहोस्",
	Remove:         "हटाउनुहोस्",
	NoAccounts:     "कुनै खाता छैन।",
	NoHistory:      "इतिहास छैन।",
	LogoutTokens:   "Logout (token मेट्नुहोस्)",
	RemoveAccount:  "यो खाता हटाउनुहोस्",
	LogoutAll:      "सबै logout / सबै data मेट्नुहोस्",
	LoggedOut:      "Logout भयो। Token मेटियो।",
	AccountRemoved: "खाता हटाइयो।",
	AllDeleted:     "सबै खाता र token मेटियो।",
	CloseTitle:     "Ncell Claim बन्द गर्ने?",
	CloseBody:      "Background मा चलाइराख्दा auto-claim watch अन रहन्छ (दाबी नभएसम्म हरेक ३० मिनेटमा जाँच)। Window फेरि खोल्न app फेरि चलाउनुहोस्; रोक्न --quit प्रयोग गर्नुहोस्।",
	KeepBackground: "Background मा चलाइराख्नुहोस्",
	Cancel:         "रद्द गर्नुहोस्",
	Remember:       "मेरो छनोट सम्झनुहोस्",
	ConfirmTitle:   "पक्का हो?",
	DeleteAllBody:  "यसले सबै खाता, token र state file मेट्छ। हरेक नम्बरका लागि फेरि OTP login चाहिन्छ। यो फर्काउन मिल्दैन।",
	AlsoHistory:    "दाबी इतिहास पनि मेट्नुहोस्",
	Delete:         "मेट्नुहोस्",
	RemoveBody:     "यसले सक्रिय खाता र त्यसको token हटाउँछ। यो नम्बरका लागि फेरि OTP login चाहिन्छ।",
	CloseBehavior:  "Window बन्द गर्दा",
	AskEveryTime:   "हरेक पटक सोध्नुहोस्",
	QuitOnClose:    "बन्द गर्नुहोस्",
	Background:     "Background मा राख्नुहोस्",
	Theme:          "Theme",
	Auto:           "Auto",
	Light:          "Light",
	Dark:           "Dark",
	Language:       "भाषा",
	LastCheck:      "अन्तिम जाँच",
	Pack:           "प्याक",
	BackgroundNote: "यो unofficial tool हो, Ncell सँग सम्बन्धित छैन। OTP/token Ncell मा मात्र जान्छ।",
}

func stringsFor(lang string) uiStrings {
	if lang == "ne" {
		return ne
	}
	return en
}
