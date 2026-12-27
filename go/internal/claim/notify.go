package claim

import (
	"os/exec"
	"runtime"
	"strings"
)

// Notify sends a desktop notification, degrading silently if unavailable.
func Notify(title, body string) {
	switch runtime.GOOS {
	case "linux":
		_ = exec.Command("notify-send", title, body).Run()
	case "darwin":
		script := `display notification "` + escapeApple(body) + `" with title "` + escapeApple(title) + `"`
		_ = exec.Command("osascript", "-e", script).Run()
	case "windows":
		ps := `[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null; ` +
			`$t = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02); ` +
			`$t.GetElementsByTagName('text')[0].AppendChild($t.CreateTextNode('` + escapePS(title) + `')) | Out-Null; ` +
			`$t.GetElementsByTagName('text')[1].AppendChild($t.CreateTextNode('` + escapePS(body) + `')) | Out-Null; ` +
			`[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('Ncell Free 100MB Claim').Show([Windows.UI.Notifications.ToastNotification]::new($t))`
		_ = exec.Command("powershell", "-NoProfile", "-Command", ps).Run()
	}
}

func escapeApple(s string) string {
	return strings.ReplaceAll(strings.ReplaceAll(s, `\`, `\\`), `"`, `\"`)
}

func escapePS(s string) string {
	return strings.ReplaceAll(s, `'`, `''`)
}
