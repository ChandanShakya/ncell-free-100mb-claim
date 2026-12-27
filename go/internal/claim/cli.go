package claim

import (
	"bufio"
	"errors"
	"fmt"
	"os"
	"strings"
)

// RunCLI handles terminal actions shared by GUI and TUI binaries.
// Returns exit code.
func RunCLI(app *App, dryRun, login, force, watch, claimAll bool) int {
	if login || app.Active() == nil || !app.Active().LoggedIn() {
		if err := InteractiveLogin(app); err != nil {
			return reportErr(err)
		}
		if login && !dryRun && !watch && !claimAll {
			// --login alone: continue to check like the Python script does
		}
	}
	if watch {
		fmt.Println("Watch mode: checking every 30 minutes until claimed today. Ctrl+C to stop.")
		app.SetWatch(true)
		select {} // block; watchLoop does the work
	}
	if claimAll {
		for _, line := range app.ClaimAll(force) {
			fmt.Println(line)
		}
		return 0
	}
	if dryRun {
		info, err := app.Check()
		if err != nil {
			return reportErr(err)
		}
		fmt.Println("Matched:", info)
		fmt.Println("Dry run: not subscribing.")
		return 0
	}
	msg, err := app.Claim(force)
	if err != nil {
		return reportErr(err)
	}
	fmt.Println(msg)
	return 0
}

func InteractiveLogin(app *App) error {
	fmt.Println("Warning: Ncell allows one session per number; this login will log your phone app out.")
	reader := bufio.NewReader(os.Stdin)
	fmt.Print("Ncell number: ")
	number, _ := reader.ReadString('\n')
	fmt.Print("Label (optional, e.g. Mine/Mom/Dad): ")
	label, _ := reader.ReadString('\n')
	if err := app.StartLogin(strings.TrimSpace(number), strings.TrimSpace(label)); err != nil {
		return err
	}
	fmt.Print("OTP: ")
	otp, _ := reader.ReadString('\n')
	if err := app.VerifyOTP(strings.TrimSpace(otp)); err != nil {
		return err
	}
	fmt.Println("Logged in as", MaskMSISDN(app.Active().MSISDN))
	return nil
}

func reportErr(err error) int {
	fmt.Fprintln(os.Stderr, err)
	var ee *ExitError
	if errors.As(err, &ee) {
		return ee.code
	}
	return 1
}

// ExitCode maps an error to the Python script's exit codes.
func ExitCode(err error) int {
	var ee *ExitError
	if errors.As(err, &ee) {
		return ee.code
	}
	return 1
}
