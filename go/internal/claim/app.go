package claim

import (
	"fmt"
	"sync"
	"time"
)

// App holds shared claim state for GUI and TUI front-ends (multi-account).
type App struct {
	mu        sync.Mutex
	snapMu    sync.Mutex
	lastSnap  Snapshot
	Store     *Store
	WatchOn   bool
	LastCheck string
	LastError string
	PackInfo  string
	stopWatch chan struct{}
	pending   *Account // account awaiting OTP verification
}

func NewApp(statePath string) (*App, error) {
	if statePath == "" {
		statePath = DefaultStatePath()
	}
	s, err := LoadStore(statePath)
	if err != nil {
		return nil, err
	}
	return &App{Store: s}, nil
}

func (a *App) clientFor(acc *Account) *Client {
	return NewClient(acc, a.Store.Save)
}

func (a *App) Active() *Account { return a.Store.Active() }

func (a *App) Status() map[string]any {
	a.mu.Lock()
	defer a.mu.Unlock()
	accounts := []map[string]any{}
	for _, acc := range a.Store.Accounts {
		accounts = append(accounts, map[string]any{
			"label": acc.Label, "number": MaskMSISDN(acc.MSISDN), "msisdn": acc.MSISDN,
			"loggedIn": acc.LoggedIn(), "claimedToday": acc.ClaimedToday(),
			"active": a.Store.Active() == acc,
		})
	}
	active := a.Store.Active()
	status := map[string]any{
		"accounts": accounts, "date": NepalToday(), "watch": a.WatchOn,
		"lastCheck": a.LastCheck, "lastError": a.LastError, "pack": a.PackInfo,
		"history": a.Store.History(20),
	}
	if active != nil {
		status["loggedIn"] = active.LoggedIn()
		status["number"] = MaskMSISDN(active.MSISDN)
		status["claimedToday"] = active.ClaimedToday()
	}
	return status
}

func (a *App) SwitchAccount(msisdn string) error {
	a.mu.Lock()
	defer a.mu.Unlock()
	for _, acc := range a.Store.Accounts {
		if acc.MSISDN == msisdn {
			a.Store.ActiveMSISDN = msisdn
			return a.Store.Save()
		}
	}
	return fmt.Errorf("account not found")
}

func (a *App) checkAccount(acc *Account) (string, error) {
	if !acc.LoggedIn() {
		return "", LoginNeeded("not logged in for " + MaskMSISDN(acc.MSISDN))
	}
	cl := a.clientFor(acc)
	result, err := cl.Authenticated(func() (any, error) { return cl.FetchAllPlans() })
	a.LastCheck = time.Now().In(nepalTZ).Format("15:04:05")
	if err != nil {
		a.LastError = err.Error()
		return "", err
	}
	pack, score, tied := FindFreePack(result.(*Catalog))
	if pack == nil {
		a.PackInfo = ""
		if tied {
			err = PackNotFound("two different Rs. 0 / 1-day / 100MB packs tie; claiming nothing")
		} else {
			err = PackNotFound("free 100MB pack is not in the catalog right now (it usually appears later in the day)")
		}
		a.LastError = err.Error()
		return "", err
	}
	a.PackInfo = DescribePack(pack, score)
	a.LastError = ""
	return a.PackInfo, nil
}

func (a *App) Check() (string, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	acc := a.Store.Active()
	if acc == nil {
		return "", LoginNeeded("no account saved")
	}
	return a.checkAccount(acc)
}

func (a *App) claimAccount(acc *Account, force bool) (string, error) {
	if acc.ClaimedToday() && !force {
		return fmt.Sprintf("Already claimed today (%s) for %s.", NepalToday(), MaskMSISDN(acc.MSISDN)), nil
	}
	if !acc.LoggedIn() {
		return "", LoginNeeded("not logged in for " + MaskMSISDN(acc.MSISDN))
	}
	cl := a.clientFor(acc)
	result, err := cl.Authenticated(func() (any, error) { return cl.FetchAllPlans() })
	a.LastCheck = time.Now().In(nepalTZ).Format("15:04:05")
	if err != nil {
		a.LastError = err.Error()
		a.Store.AppendHistory(acc.MSISDN, "failed: "+err.Error(), "")
		Notify("Ncell claim failed", MaskMSISDN(acc.MSISDN)+": "+err.Error())
		return "", err
	}
	pack, score, tied := FindFreePack(result.(*Catalog))
	if pack == nil {
		if tied {
			err = PackNotFound("two different Rs. 0 / 1-day / 100MB packs tie; claiming nothing")
		} else {
			err = PackNotFound("free 100MB pack is not in the catalog right now (it usually appears later in the day)")
		}
		a.LastError = err.Error()
		return "", err
	}
	a.PackInfo = DescribePack(pack, score)
	if _, ok := FreePackScore(pack); !ok {
		return "", fmt.Errorf("matched pack no longer passes the Rs. 0 / 1-day / 100MB checks; not claiming")
	}
	if _, err := cl.Authenticated(func() (any, error) { return nil, cl.Subscribe(pack) }); err != nil {
		a.LastError = err.Error()
		a.Store.AppendHistory(acc.MSISDN, "failed: "+err.Error(), PackTitle(pack))
		Notify("Ncell claim failed", MaskMSISDN(acc.MSISDN)+": "+err.Error())
		return "", err
	}
	acc.LastClaimDate = NepalToday()
	acc.LastClaimCode = SubscriptionCode(pack)
	if err := a.Store.Save(); err != nil {
		return "", err
	}
	a.LastError = ""
	a.Store.AppendHistory(acc.MSISDN, "claimed", PackTitle(pack))
	Notify("Ncell free 100MB claimed", MaskMSISDN(acc.MSISDN)+" — "+PackTitle(pack))
	return fmt.Sprintf("Claimed: %s (100MB, Rs. 0) for %s on %s.", PackTitle(pack), MaskMSISDN(acc.MSISDN), NepalToday()), nil
}

func (a *App) Claim(force bool) (string, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	acc := a.Store.Active()
	if acc == nil {
		return "", LoginNeeded("no account saved")
	}
	msg, err := a.claimAccount(acc, force)
	if err == nil {
		a.setWatchLocked(false)
	}
	return msg, err
}

// ClaimAll claims sequentially for every logged-in account.
func (a *App) ClaimAll(force bool) []string {
	a.mu.Lock()
	defer a.mu.Unlock()
	var results []string
	for _, acc := range a.Store.Accounts {
		label := acc.Label
		if label == "" {
			label = MaskMSISDN(acc.MSISDN)
		}
		msg, err := a.claimAccount(acc, force)
		if err != nil {
			results = append(results, label+": "+err.Error())
		} else {
			results = append(results, label+": "+msg)
		}
	}
	if len(results) == 0 {
		results = append(results, "No accounts saved.")
	}
	return results
}

func (a *App) StartLogin(number, label string) error {
	a.mu.Lock()
	defer a.mu.Unlock()
	msisdn, err := NormalizeMSISDN(number)
	if err != nil {
		return err
	}
	acc := a.Store.GetOrCreate(msisdn, label)
	a.pending = acc
	return a.clientFor(acc).StartLogin(msisdn)
}

func (a *App) VerifyOTP(otp string) error {
	a.mu.Lock()
	defer a.mu.Unlock()
	acc := a.pending
	if acc == nil {
		acc = a.Store.Active()
	}
	if acc == nil {
		return LoginNeeded("no login in progress")
	}
	if err := a.clientFor(acc).VerifyOTP(otp); err != nil {
		return err
	}
	a.Store.ActiveMSISDN = acc.MSISDN
	a.pending = nil
	return a.Store.Save()
}

// Logout logs out the active account: its tokens are deleted from the
// state file. With remove, the account itself is deleted too. Other
// accounts are untouched; watch keeps running for them, and stops when
// no logged-in account remains.
func (a *App) Logout(remove bool) error {
	a.mu.Lock()
	defer a.mu.Unlock()
	acc := a.Store.Active()
	if acc == nil {
		return nil
	}
	if a.pending == acc {
		a.pending = nil
	}
	if remove {
		a.Store.Remove(acc.MSISDN)
	} else {
		acc.ClearAuth()
	}
	a.PackInfo = ""
	a.LastError = ""
	if err := a.Store.Save(); err != nil {
		return err
	}
	a.stopWatchIfIdleLocked()
	return nil
}

// LogoutAll deletes all saved data: every account, every token, and the
// state file itself. History is deleted only when deleteHistory is
// true. Watch is stopped. Callers must confirm with the user first.
func (a *App) LogoutAll(deleteHistory bool) error {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.setWatchLocked(false)
	a.pending = nil
	a.PackInfo = ""
	a.LastError = ""
	a.LastCheck = ""
	return a.Store.ClearAll(deleteHistory)
}

func (a *App) stopWatchIfIdleLocked() {
	for _, acc := range a.Store.Accounts {
		if acc.LoggedIn() {
			return
		}
	}
	a.setWatchLocked(false)
}

// AnyLoggedIn reports whether at least one saved account has tokens.
func (a *App) AnyLoggedIn() bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	for _, acc := range a.Store.Accounts {
		if acc.LoggedIn() {
			return true
		}
	}
	return false
}

// AccountSnapshot is one account row for front-ends.
type AccountSnapshot struct {
	Label        string
	MSISDN       string
	Masked       string
	LoggedIn     bool
	ClaimedToday bool
	Active       bool
}

// Snapshot is a typed view of app state for front-ends (Status is the
// map form kept for compatibility).
type Snapshot struct {
	Accounts    []AccountSnapshot
	Active      *AccountSnapshot
	Date        string
	Watch       bool
	LastCheck   string
	LastError   string
	Pack        string
	History     []string
	AnyLoggedIn bool
	AllClaimed  bool // every logged-in account claimed today (and ≥1 exists)
}

// Snapshot never blocks the caller: while a network claim holds the
// app lock, it returns the last computed snapshot. Front-ends can call
// it every frame and show a busy state instead of freezing.
func (a *App) Snapshot() Snapshot {
	if !a.mu.TryLock() {
		a.snapMu.Lock()
		defer a.snapMu.Unlock()
		return a.lastSnap
	}
	defer a.mu.Unlock()
	snap := Snapshot{
		Date: NepalToday(), Watch: a.WatchOn,
		LastCheck: a.LastCheck, LastError: a.LastError, Pack: a.PackInfo,
		History: a.Store.History(20),
	}
	active := a.Store.Active()
	loggedIn := 0
	claimed := 0
	for _, acc := range a.Store.Accounts {
		row := AccountSnapshot{
			Label: acc.Label, MSISDN: acc.MSISDN, Masked: MaskMSISDN(acc.MSISDN),
			LoggedIn: acc.LoggedIn(), ClaimedToday: acc.ClaimedToday(),
			Active: acc == active,
		}
		snap.Accounts = append(snap.Accounts, row)
		if row.Active {
			r := row
			snap.Active = &r
		}
		if acc.LoggedIn() {
			loggedIn++
			if acc.ClaimedToday() {
				claimed++
			}
		}
	}
	snap.AnyLoggedIn = loggedIn > 0
	snap.AllClaimed = loggedIn > 0 && claimed == loggedIn
	a.snapMu.Lock()
	a.lastSnap = snap
	a.snapMu.Unlock()
	return snap
}

// RemoveAccount deletes one saved account and its tokens by number
// (Logout(true) only removes the active one).
func (a *App) RemoveAccount(msisdn string) error {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.pending != nil && a.pending.MSISDN == msisdn {
		a.pending = nil
	}
	a.Store.Remove(msisdn)
	if err := a.Store.Save(); err != nil {
		return err
	}
	a.stopWatchIfIdleLocked()
	return nil
}

func (a *App) SetWatch(on bool) {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.setWatchLocked(on)
}

func (a *App) setWatchLocked(on bool) {
	if on == a.WatchOn {
		return
	}
	a.WatchOn = on
	if on {
		a.stopWatch = make(chan struct{})
		go a.watchLoop(a.stopWatch)
	} else if a.stopWatch != nil {
		close(a.stopWatch)
		a.stopWatch = nil
	}
}

func (a *App) watchLoop(stop chan struct{}) {
	// Immediate attempt, then every 30 minutes until all claimed today.
	a.ClaimAll(false)
	ticker := time.NewTicker(30 * time.Minute)
	defer ticker.Stop()
	for {
		select {
		case <-stop:
			return
		case <-ticker.C:
			a.ClaimAll(false)
			a.mu.Lock()
			allClaimed := len(a.Store.Accounts) > 0
			for _, acc := range a.Store.Accounts {
				if acc.LoggedIn() && !acc.ClaimedToday() {
					allClaimed = false
				}
			}
			a.mu.Unlock()
			if allClaimed {
				a.SetWatch(false)
				return
			}
		}
	}
}
