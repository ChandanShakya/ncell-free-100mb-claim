// Command gui is the native-window GUI for the Ncell free 100MB claim
// tool (Gio, gioui.org). Claim-only. No browser, no HTTP server, no
// bound TCP port: the only socket is a Unix-domain instance socket
// beside the state file, used so relaunching reopens the running app
// and --quit can stop a background instance.
//
// Closing the window asks (by default): Quit / Keep running in
// background / Cancel, with a remember-my-choice checkbox persisted in
// settings.json beside the state file. Background keeps the process
// and the auto-claim watch alive with no window; Gio has no system
// tray API, so relaunching the binary reopens the window and --quit
// stops it (see README.md).
package main

import (
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"sync"
	"sync/atomic"

	"gioui.org/app"
	"gioui.org/io/system"
	"gioui.org/widget/material"

	"github.com/ChandanShakya/ncell-free-100mb-claim/go/internal/claim"
)

type controller struct {
	app       *claim.App
	settings  *claim.Settings
	theme     *material.Theme
	osDark    bool
	statePath string
	instance  *claim.Instance

	forceQuit atomic.Bool
	reopen    chan struct{}

	mu      sync.Mutex
	win     *app.Window
	lastMsg string
}

func (c *controller) setWindow(w *app.Window) {
	c.mu.Lock()
	c.win = w
	c.mu.Unlock()
}

func (c *controller) window() *app.Window {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.win
}

// handleCommand serves instance-socket commands from a second launch.
func (c *controller) handleCommand(cmd string) {
	switch cmd {
	case "open":
		if w := c.window(); w != nil {
			w.Perform(system.ActionRaise)
			w.Invalidate()
		} else {
			select {
			case c.reopen <- struct{}{}:
			default:
			}
		}
	case "quit":
		c.forceQuit.Store(true)
		if w := c.window(); w != nil {
			w.Perform(system.ActionClose)
			w.Invalidate()
		} else {
			c.shutdown()
			os.Exit(0)
		}
	}
}

func (c *controller) shutdown() {
	c.app.SetWatch(false)
	if c.instance != nil {
		c.instance.Release()
	}
}

// run owns the window lifecycle: show window; on background, wait
// windowless (watch keeps running) until reopened or quit.
func (c *controller) run() {
	for {
		action := runWindow(c)
		if action != "background" {
			c.shutdown()
			os.Exit(0)
		}
		// Background: no window, no tray (Gio has none). Watch on so
		// auto-claim continues; tell the user how to get back in.
		if c.app.AnyLoggedIn() {
			c.app.SetWatch(true)
		}
		claim.Notify("Ncell Claim running in background",
			"Auto-claim watch is on. Relaunch the app to reopen; run with --quit to stop.")
		<-c.reopen
	}
}

func main() {
	dryRun := flag.Bool("dry-run", false, "check pack only, do not claim (terminal)")
	login := flag.Bool("login", false, "force OTP login in terminal")
	force := flag.Bool("force", false, "ignore already-claimed-today record")
	watch := flag.Bool("watch", false, "auto-claim in terminal: check every 30 min until claimed")
	claimAll := flag.Bool("claim-all", false, "claim for all saved accounts (terminal)")
	selfTest := flag.Bool("self-test", false, "run offline matcher checks and exit")
	quit := flag.Bool("quit", false, "stop a running GUI instance (e.g. one in the background) and exit")
	statePath := flag.String("state", "", "state file path")
	flag.Parse()

	if *selfTest {
		os.Exit(claim.RunSelfTest(fixturesPath()))
	}
	state := *statePath
	if state == "" {
		state = claim.DefaultStatePath()
	}
	if *quit {
		ok, _ := claim.SendInstanceCommand(state, "quit")
		if ok {
			fmt.Println("Quit sent to the running instance.")
			return
		}
		fmt.Println("No running instance found.")
		return
	}

	claimApp, err := claim.NewApp(state)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	if *dryRun || *login || *force || *watch || *claimAll {
		os.Exit(claim.RunCLI(claimApp, *dryRun, *login, *force, *watch, *claimAll))
	}

	ctrl := &controller{
		app: claimApp, settings: claim.LoadSettings(state),
		theme: newTheme(), osDark: osPrefersDark(), statePath: state,
		reopen: make(chan struct{}, 1),
	}
	inst, existing, err := claim.StartInstance(state, ctrl.handleCommand)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	if existing {
		// Already running (maybe in the background): reopen it.
		_, _ = claim.SendInstanceCommand(state, "open")
		fmt.Println("Already running; reopening its window.")
		return
	}
	ctrl.instance = inst
	go ctrl.run()
	app.Main()
}

func fixturesPath() string {
	for _, p := range []string{
		"shared/matcher-fixtures.json",
		"../shared/matcher-fixtures.json",
		"../../shared/matcher-fixtures.json",
		"../../../shared/matcher-fixtures.json",
	} {
		if _, err := os.Stat(p); err == nil {
			return p
		}
	}
	if exe, err := os.Executable(); err == nil {
		p := filepath.Join(filepath.Dir(exe), "shared", "matcher-fixtures.json")
		if _, err := os.Stat(p); err == nil {
			return p
		}
	}
	return ""
}
