//go:build windows

package main

import "golang.org/x/sys/windows/registry"

// osPrefersDark reads the Windows app-theme setting. Gio has no OS
// dark-mode query, so detection is best-effort per platform; the
// Settings panel can always override it.
func osPrefersDark() bool {
	key, err := registry.OpenKey(registry.CURRENT_USER,
		`Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`, registry.QUERY_VALUE)
	if err != nil {
		return false
	}
	defer key.Close()
	light, _, err := key.GetIntegerValue("AppsUseLightTheme")
	return err == nil && light == 0
}
