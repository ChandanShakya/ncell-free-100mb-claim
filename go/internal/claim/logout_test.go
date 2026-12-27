package claim

import (
	"os"
	"path/filepath"
	"testing"
)

func testApp(t *testing.T) *App {
	t.Helper()
	app, err := NewApp(filepath.Join(t.TempDir(), "state.json"))
	if err != nil {
		t.Fatal(err)
	}
	for _, n := range []string{"9800000001", "9800000002"} {
		acc := app.Store.GetOrCreate(n, "")
		acc.AccessToken = "access-" + n
		acc.RefreshToken = "refresh-" + n
		acc.ExpiresAtMs = 9999999999999
		acc.LastClaimDate = NepalToday()
	}
	app.Store.ActiveMSISDN = "9800000001"
	if err := app.Store.Save(); err != nil {
		t.Fatal(err)
	}
	app.Store.AppendHistory("9800000001", "claimed", "Daily Free 100MB")
	return app
}

func reload(t *testing.T, app *App) *Store {
	t.Helper()
	s, err := LoadStore(app.Store.Path())
	if err != nil {
		t.Fatal(err)
	}
	return s
}

func TestLogoutDeletesOnlyActiveTokens(t *testing.T) {
	app := testApp(t)
	if err := app.Logout(false); err != nil {
		t.Fatal(err)
	}
	s := reload(t, app)
	if len(s.Accounts) != 2 {
		t.Fatalf("accounts = %d, want 2 (logout keeps the account)", len(s.Accounts))
	}
	if s.Accounts[0].LoggedIn() || s.Accounts[0].AccessToken != "" || s.Accounts[0].RefreshToken != "" {
		t.Fatal("active account tokens not deleted")
	}
	if !s.Accounts[1].LoggedIn() {
		t.Fatal("other account must stay logged in")
	}
}

func TestLogoutRemoveDeletesAccount(t *testing.T) {
	app := testApp(t)
	if err := app.Logout(true); err != nil {
		t.Fatal(err)
	}
	s := reload(t, app)
	if len(s.Accounts) != 1 || s.Accounts[0].MSISDN != "9800000002" {
		t.Fatalf("accounts after remove: %+v", s.Accounts)
	}
	if s.ActiveMSISDN != "9800000002" {
		t.Fatalf("active = %q, want remaining account", s.ActiveMSISDN)
	}
}

func TestLogoutAllDeletesStateKeepsHistory(t *testing.T) {
	app := testApp(t)
	app.SetWatch(true)
	if err := app.LogoutAll(false); err != nil {
		t.Fatal(err)
	}
	if app.WatchOn {
		t.Fatal("watch must stop on logout-all")
	}
	if _, err := os.Stat(app.Store.Path()); !os.IsNotExist(err) {
		t.Fatal("state file must be deleted")
	}
	if len(app.Store.Accounts) != 0 || app.AnyLoggedIn() {
		t.Fatal("in-memory accounts must be empty")
	}
	if len(app.Store.History(20)) == 0 {
		t.Fatal("history must survive when deleteHistory=false")
	}
	// A fresh load sees no accounts (nothing resurrects).
	if s := reload(t, app); len(s.Accounts) != 0 {
		t.Fatal("accounts resurfaced after logout-all")
	}
}

func TestLogoutAllDeletesHistoryWhenAsked(t *testing.T) {
	app := testApp(t)
	if err := app.LogoutAll(true); err != nil {
		t.Fatal(err)
	}
	if len(app.Store.History(20)) != 0 {
		t.Fatal("history must be deleted when deleteHistory=true")
	}
	if _, err := os.Stat(filepath.Join(filepath.Dir(app.Store.Path()), "history.log")); !os.IsNotExist(err) {
		t.Fatal("history file must be gone")
	}
}

func TestSettingsRoundTripAndDefaults(t *testing.T) {
	state := filepath.Join(t.TempDir(), "state.json")
	s := LoadSettings(state)
	if s.CloseAction != CloseAsk || s.Lang != "en" || s.Theme != "auto" {
		t.Fatalf("defaults = %+v, want ask/en/auto", s)
	}
	s.CloseAction = CloseBackground
	s.Lang = "ne"
	s.Theme = "dark"
	if err := s.Save(); err != nil {
		t.Fatal(err)
	}
	got := LoadSettings(state)
	if got.CloseAction != CloseBackground || got.Lang != "ne" || got.Theme != "dark" {
		t.Fatalf("round trip = %+v", got)
	}
	// Corrupt settings fall back to defaults, never block.
	if err := os.WriteFile(SettingsPath(state), []byte("{nope"), 0o600); err != nil {
		t.Fatal(err)
	}
	if got := LoadSettings(state); got.CloseAction != CloseAsk {
		t.Fatalf("corrupt settings closeAction = %q, want ask", got.CloseAction)
	}
}

func TestInstanceOpenQuitAndStaleSocket(t *testing.T) {
	state := filepath.Join(t.TempDir(), "state.json")
	cmds := make(chan string, 4)
	inst, existing, err := StartInstance(state, func(cmd string) { cmds <- cmd })
	if err != nil || existing || inst == nil {
		t.Fatalf("start: inst=%v existing=%v err=%v", inst, existing, err)
	}
	// Second start sees the live instance.
	if _, existing, err := StartInstance(state, nil); err != nil || !existing {
		t.Fatalf("second start: existing=%v err=%v", existing, err)
	}
	if ok, _ := SendInstanceCommand(state, "open"); !ok {
		t.Fatal("open command not acknowledged")
	}
	if cmd := <-cmds; cmd != "open" {
		t.Fatalf("handler got %q, want open", cmd)
	}
	inst.Release()
	if ok, _ := SendInstanceCommand(state, "open"); ok {
		t.Fatal("command acknowledged after release")
	}
	// Stale socket file is replaced, not fatal.
	if err := os.WriteFile(instanceSocketPath(state), []byte("stale"), 0o600); err != nil {
		t.Fatal(err)
	}
	inst2, existing, err := StartInstance(state, nil)
	if err != nil || existing || inst2 == nil {
		t.Fatalf("stale restart: existing=%v err=%v", existing, err)
	}
	inst2.Release()
}
