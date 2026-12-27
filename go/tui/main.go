// Command tui is the terminal UI for the Ncell free 100MB claim tool.
// Claim-only, line-based menu (works on Linux, Windows, macOS terminals).
package main

import (
	"bufio"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"

	"github.com/ChandanShakya/ncell-free-100mb-claim/go/internal/claim"
)

func main() {
	dryRun := flag.Bool("dry-run", false, "check pack only, do not claim")
	login := flag.Bool("login", false, "force OTP login first")
	force := flag.Bool("force", false, "ignore already-claimed-today record")
	watch := flag.Bool("watch", false, "auto-claim: check every 30 min until claimed")
	claimAll := flag.Bool("claim-all", false, "claim for all saved accounts")
	selfTest := flag.Bool("self-test", false, "run offline matcher checks and exit")
	quit := flag.Bool("quit", false, "stop a running GUI instance (e.g. one in the background) and exit")
	statePath := flag.String("state", "", "state file path")
	flag.Parse()

	if *selfTest {
		os.Exit(claim.RunSelfTest(fixturesPath()))
	}
	if *quit {
		state := *statePath
		if state == "" {
			state = claim.DefaultStatePath()
		}
		if ok, _ := claim.SendInstanceCommand(state, "quit"); ok {
			fmt.Println("Quit sent to the running instance.")
		} else {
			fmt.Println("No running instance found.")
		}
		return
	}
	app, err := claim.NewApp(*statePath)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	if *dryRun || *login || *force || *watch || *claimAll {
		os.Exit(claim.RunCLI(app, *dryRun, *login, *force, *watch, *claimAll))
	}
	menu(app)
}

func fixturesPath() string {
	for _, p := range []string{"shared/matcher-fixtures.json", "../shared/matcher-fixtures.json", "../../shared/matcher-fixtures.json", "../../../shared/matcher-fixtures.json"} {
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

func menu(app *claim.App) {
	reader := bufio.NewReader(os.Stdin)
	for {
		status := app.Status()
		fmt.Println("\n=== Ncell Free 100MB Claim ===")
		if loggedIn, _ := status["loggedIn"].(bool); loggedIn {
			fmt.Printf("Account: %s | %s | claimed today: %v | watch: %v\n",
				status["number"], status["date"], status["claimedToday"], status["watch"])
		} else {
			fmt.Println("Not logged in.")
		}
		fmt.Println("1) Login with OTP (warning: logs phone app out)")
		fmt.Println("2) Check pack")
		fmt.Println("3) Claim 100MB")
		fmt.Println("4) Claim all accounts")
		fmt.Println("5) Switch account")
		fmt.Println("6) Toggle auto-claim watch (30 min)")
		fmt.Println("7) History")
		fmt.Println("8) Logout (delete tokens)")
		fmt.Println("9) Remove account")
		fmt.Println("10) Logout all / delete all saved data")
		fmt.Println("0) Quit")
		fmt.Print("Choice: ")
		choice, _ := reader.ReadString('\n')
		switch strings.TrimSpace(choice) {
		case "1":
			if err := claim.InteractiveLogin(app); err != nil {
				fmt.Println("Error:", err)
			}
		case "2":
			info, err := app.Check()
			if err != nil {
				fmt.Println("Error:", err)
			} else {
				fmt.Println("Matched:", info)
			}
		case "3":
			msg, err := app.Claim(false)
			if err != nil {
				fmt.Println("Error:", err)
			} else {
				fmt.Println(msg)
			}
		case "4":
			for _, line := range app.ClaimAll(false) {
				fmt.Println(line)
			}
		case "5":
			accounts := app.Store.Accounts
			for i, acc := range accounts {
				fmt.Printf("%d) %s %s claimedToday=%v\n", i+1, acc.Label, claim.MaskMSISDN(acc.MSISDN), acc.ClaimedToday())
			}
			fmt.Print("Account number: ")
			input, _ := reader.ReadString('\n')
			if n, err := strconv.Atoi(strings.TrimSpace(input)); err == nil && n >= 1 && n <= len(accounts) {
				_ = app.SwitchAccount(accounts[n-1].MSISDN)
			}
		case "6":
			app.SetWatch(!app.WatchOn)
			fmt.Println("Watch:", app.WatchOn)
		case "7":
			for _, line := range app.Store.History(20) {
				fmt.Println(line)
			}
		case "8":
			_ = app.Logout(false)
			fmt.Println("Logged out, tokens deleted.")
		case "9":
			_ = app.Logout(true)
			fmt.Println("Account removed.")
		case "10":
			fmt.Println("This deletes EVERY saved account and token and the state file.")
			fmt.Print("Type yes to confirm: ")
			confirm, _ := reader.ReadString('\n')
			if strings.TrimSpace(confirm) != "yes" {
				fmt.Println("Cancelled; nothing deleted.")
				break
			}
			fmt.Print("Also delete claim history? [y/N]: ")
			hist, _ := reader.ReadString('\n')
			deleteHistory := strings.EqualFold(strings.TrimSpace(hist), "y")
			if err := app.LogoutAll(deleteHistory); err != nil {
				fmt.Println("Error:", err)
			} else {
				fmt.Println("All saved accounts and tokens deleted.")
			}
		case "0", "":
			return
		default:
			fmt.Println("Unknown choice.")
		}
	}
}
