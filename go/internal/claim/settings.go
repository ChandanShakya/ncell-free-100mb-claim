package claim

import (
	"encoding/json"
	"os"
	"path/filepath"
)

// Close actions for the GUI window-close dialog.
const (
	CloseAsk        = "ask"        // show Quit / Background / Cancel every time (default)
	CloseQuit       = "quit"       // closing the window quits the app
	CloseBackground = "background" // closing the window keeps watch running
)

// Settings are per-user GUI preferences, stored in settings.json beside
// the state file. No tokens or account data live here.
type Settings struct {
	CloseAction string `json:"closeAction"` // ask | quit | background
	Lang        string `json:"lang"`        // en | ne
	Theme       string `json:"theme"`       // auto | light | dark
	path        string
}

func SettingsPath(statePath string) string {
	return filepath.Join(filepath.Dir(statePath), "settings.json")
}

// LoadSettings reads settings beside the state file. A missing or
// unreadable file yields defaults (ask / en / auto), never an error:
// preferences must not block claiming.
func LoadSettings(statePath string) *Settings {
	s := &Settings{CloseAction: CloseAsk, Lang: "en", Theme: "auto", path: SettingsPath(statePath)}
	data, err := os.ReadFile(s.path)
	if err != nil {
		return s
	}
	_ = json.Unmarshal(data, s)
	s.path = SettingsPath(statePath)
	switch s.CloseAction {
	case CloseAsk, CloseQuit, CloseBackground:
	default:
		s.CloseAction = CloseAsk
	}
	if s.Lang != "ne" {
		s.Lang = "en"
	}
	switch s.Theme {
	case "auto", "light", "dark":
	default:
		s.Theme = "auto"
	}
	return s
}

func (s *Settings) Save() error {
	dir := filepath.Dir(s.path)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	payload, err := json.Marshal(s)
	if err != nil {
		return err
	}
	tmp, err := os.CreateTemp(dir, ".settings-*.tmp")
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
	if err := tmp.Close(); err != nil {
		return err
	}
	if err := os.Rename(tmpName, s.path); err != nil {
		return err
	}
	_ = os.Chmod(s.path, 0o600)
	return nil
}
