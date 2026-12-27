//go:build !windows

package main

import (
	"os"
	"os/exec"
	"runtime"
	"strings"
)

// osPrefersDark is best-effort: Gio has no OS dark-mode query, so check
// GNOME's color-scheme on Linux and AppleInterfaceStyle on macOS. The
// Settings panel can always override it.
func osPrefersDark() bool {
	switch runtime.GOOS {
	case "darwin":
		out, err := exec.Command("defaults", "read", "-g", "AppleInterfaceStyle").Output()
		return err == nil && strings.Contains(string(out), "Dark")
	default:
		if out, err := exec.Command("gsettings", "get",
			"org.gnome.desktop.interface", "color-scheme").Output(); err == nil {
			return strings.Contains(string(out), "dark")
		}
		return strings.Contains(strings.ToLower(os.Getenv("GTK_THEME")), "dark")
	}
}
