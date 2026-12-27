package claim

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"runtime"
	"strconv"
	"strings"
	"time"
)

// Account is one saved Ncell number profile.
type Account struct {
	Label         string `json:"label"`
	MSISDN        string `json:"msisdn"`
	DeviceID      string `json:"deviceId"`
	AccessToken   string `json:"accessToken"`
	RefreshToken  string `json:"refreshToken"`
	ExpiresAtMs   int64  `json:"expiresAtMs"`
	LastClaimDate string `json:"lastClaimDate"`
	LastClaimCode string `json:"lastClaimCode"`
}

func (a *Account) IsExpired() bool {
	return a.ExpiresAtMs > 0 && time.Now().UnixMilli()+30_000 >= a.ExpiresAtMs
}

func (a *Account) ClearAuth() {
	a.AccessToken = ""
	a.RefreshToken = ""
	a.ExpiresAtMs = 0
	a.LastClaimDate = ""
	a.LastClaimCode = ""
}

func (a *Account) LoggedIn() bool { return a.MSISDN != "" && a.AccessToken != "" }
func (a *Account) ClaimedToday() bool {
	return a.MSISDN != "" && a.LastClaimDate == NepalToday()
}

// Store is the on-disk multi-account state file.
type Store struct {
	Accounts     []*Account `json:"accounts"`
	ActiveMSISDN string     `json:"activeMsisdn"`
	path         string
}

func DefaultStatePath() string {
	if v := os.Getenv("NCELL_CLAIM_STATE"); v != "" {
		return expandHome(v)
	}
	if runtime.GOOS == "linux" {
		base := os.Getenv("XDG_STATE_HOME")
		if base == "" {
			home, _ := os.UserHomeDir()
			base = filepath.Join(home, ".local", "state")
		}
		return filepath.Join(expandHome(base), "ncell-free-100mb", "state.json")
	}
	dir, err := os.UserConfigDir()
	if err != nil {
		home, _ := os.UserHomeDir()
		dir = home
	}
	return filepath.Join(dir, "ncell-free-100mb", "state.json")
}

func expandHome(p string) string {
	if p == "~" || strings.HasPrefix(p, "~/") {
		home, _ := os.UserHomeDir()
		return filepath.Join(home, strings.TrimPrefix(p, "~/"))
	}
	return p
}

func LoadStore(path string) (*Store, error) {
	s := &Store{path: path}
	data, err := os.ReadFile(path)
	if os.IsNotExist(err) {
		return s, nil
	}
	if err != nil {
		return nil, fmt.Errorf("state file is unreadable (%s): %w", path, err)
	}
	if err := json.Unmarshal(data, s); err != nil {
		return nil, fmt.Errorf("state file is not valid JSON (%s): %w", path, err)
	}
	s.path = path
	if len(s.Accounts) == 0 {
		var old Account
		if err := json.Unmarshal(data, &old); err == nil && old.MSISDN != "" {
			s.Accounts = []*Account{&old}
			s.ActiveMSISDN = old.MSISDN
		}
	}
	return s, nil
}

func (s *Store) Path() string { return s.path }

func (s *Store) Save() error {
	dir := filepath.Dir(s.path)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	_ = os.Chmod(dir, 0o700)
	payload, err := json.Marshal(s)
	if err != nil {
		return err
	}
	tmp, err := os.CreateTemp(dir, ".state-*.tmp")
	if err != nil {
		return err
	}
	tmpName := tmp.Name()
	defer os.Remove(tmpName)
	_ = tmp.Chmod(0o600)
	if _, err := tmp.Write(append(payload, '\n')); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Sync(); err != nil {
		tmp.Close()
		return err
	}
	if err := tmp.Close(); err != nil {
		return err
	}
	if err := os.Rename(tmpName, s.path); err != nil {
		return err
	}
	_ = os.Chmod(s.path, 0o600)
	return nil
}

func (s *Store) Active() *Account {
	for _, a := range s.Accounts {
		if a.MSISDN == s.ActiveMSISDN {
			return a
		}
	}
	if len(s.Accounts) > 0 {
		return s.Accounts[0]
	}
	return nil
}

func (s *Store) GetOrCreate(msisdn, label string) *Account {
	for _, a := range s.Accounts {
		if a.MSISDN == msisdn {
			if label != "" {
				a.Label = label
			}
			return a
		}
	}
	a := &Account{MSISDN: msisdn, Label: label}
	s.Accounts = append(s.Accounts, a)
	return a
}

func (s *Store) Remove(msisdn string) {
	kept := s.Accounts[:0]
	for _, a := range s.Accounts {
		if a.MSISDN != msisdn {
			kept = append(kept, a)
		}
	}
	s.Accounts = kept
	if s.ActiveMSISDN == msisdn {
		s.ActiveMSISDN = ""
		if len(s.Accounts) > 0 {
			s.ActiveMSISDN = s.Accounts[0].MSISDN
		}
	}
}

// ClearAll deletes every saved account and token: the state file is
// removed from disk and the in-memory store is emptied. History is only
// deleted when deleteHistory is true (it holds no tokens, so callers ask
// separately). Settings beside the state file are left alone.
func (s *Store) ClearAll(deleteHistory bool) error {
	s.Accounts = nil
	s.ActiveMSISDN = ""
	if err := os.Remove(s.path); err != nil && !os.IsNotExist(err) {
		return err
	}
	if deleteHistory {
		if err := os.Remove(s.historyPath()); err != nil && !os.IsNotExist(err) {
			return err
		}
	}
	return nil
}

// DeleteHistory removes only the history log.
func (s *Store) DeleteHistory() error {
	if err := os.Remove(s.historyPath()); err != nil && !os.IsNotExist(err) {
		return err
	}
	return nil
}

func (s *Store) historyPath() string {
	return filepath.Join(filepath.Dir(s.path), "history.log")
}

func (s *Store) AppendHistory(msisdn, result, pack string) {
	dir := filepath.Dir(s.path)
	_ = os.MkdirAll(dir, 0o700)
	f, err := os.OpenFile(s.historyPath(), os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0o600)
	if err != nil {
		return
	}
	defer f.Close()
	ts := time.Now().In(nepalTZ).Format("2006-01-02 15:04:05")
	fmt.Fprintf(f, "%s | %s | %s | %s\n", ts, MaskMSISDN(msisdn), result, pack)
}

func (s *Store) History(limit int) []string {
	data, err := os.ReadFile(s.historyPath())
	if err != nil {
		return nil
	}
	lines := strings.Split(strings.TrimSpace(string(data)), "\n")
	if len(lines) == 1 && lines[0] == "" {
		return nil
	}
	if limit > 0 && len(lines) > limit {
		lines = lines[len(lines)-limit:]
	}
	return lines
}

var nepalTZ = time.FixedZone("NPT", 5*3600+45*60)

func NepalToday() string {
	return time.Now().In(nepalTZ).Format("2006-01-02")
}

func NormalizeMSISDN(raw string) (string, error) {
	clean := regexp.MustCompile(`[\s-]`).ReplaceAllString(raw, "")
	if strings.HasPrefix(clean, "+977") {
		clean = clean[4:]
	} else if strings.HasPrefix(clean, "977") && len(clean) == 13 {
		clean = clean[3:]
	}
	if len(clean) != 10 || !strings.HasPrefix(clean, "9") {
		return "", fmt.Errorf("enter a valid 10-digit Ncell mobile number")
	}
	if _, err := strconv.Atoi(clean); err != nil {
		return "", fmt.Errorf("enter a valid 10-digit Ncell mobile number")
	}
	return clean, nil
}

func MaskMSISDN(m string) string {
	if len(m) != 10 {
		return "***"
	}
	return m[:2] + "******" + m[8:]
}
