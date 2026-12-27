package claim

import (
	"bufio"
	"fmt"
	"net"
	"os"
	"path/filepath"
	"strings"
	"time"
)

// Single-instance guard for the GUI, via a Unix-domain socket beside the
// state file (state.json.sock). This is not a TCP port and nothing is
// served over HTTP: the socket only carries one-line commands between
// two copies of this binary on the same machine:
//
//	open  – bring the running instance's window back (relaunching the
//	        binary while it runs in the background reopens it)
//	quit  – stop the running instance (--quit flag)
//	ping  – liveness check
//
// A second double-click therefore reopens the existing GUI instead of
// racing token rotation with a second process.

func instanceSocketPath(statePath string) string {
	return statePath + ".sock"
}

type Instance struct {
	path string
	ln   net.Listener
}

// StartInstance binds the instance socket and serves commands to handler
// in a goroutine. If another live instance already holds it, existing is
// true and inst is nil. A stale socket from a crashed instance is
// replaced.
func StartInstance(statePath string, handler func(cmd string)) (inst *Instance, existing bool, err error) {
	path := instanceSocketPath(statePath)
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return nil, false, err
	}
	for attempt := 0; attempt < 2; attempt++ {
		ln, lerr := net.Listen("unix", path)
		if lerr == nil {
			_ = os.Chmod(path, 0o600)
			inst = &Instance{path: path, ln: ln}
			go inst.serve(handler)
			return inst, false, nil
		}
		// Someone may be listening, or the file is stale.
		if ok, _ := SendInstanceCommand(statePath, "ping"); ok {
			return nil, true, nil
		}
		_ = os.Remove(path)
	}
	return nil, false, fmt.Errorf("another claim instance is already running")
}

func (i *Instance) serve(handler func(cmd string)) {
	for {
		conn, err := i.ln.Accept()
		if err != nil {
			return // closed by Release
		}
		go func(conn net.Conn) {
			defer conn.Close()
			_ = conn.SetDeadline(time.Now().Add(5 * time.Second))
			line, _ := bufio.NewReader(conn).ReadString('\n')
			cmd := strings.TrimSpace(line)
			switch cmd {
			case "open", "quit", "ping":
				fmt.Fprintln(conn, "ok")
				if cmd != "ping" && handler != nil {
					handler(cmd)
				}
			default:
				fmt.Fprintln(conn, "unknown")
			}
		}(conn)
	}
}

// Release closes the socket and removes its file.
func (i *Instance) Release() {
	if i == nil {
		return
	}
	_ = i.ln.Close()
	_ = os.Remove(i.path)
}

// SendInstanceCommand sends one command to a running instance. ok is
// false when no instance is reachable (not running, or stale socket).
func SendInstanceCommand(statePath, cmd string) (ok bool, err error) {
	conn, err := net.DialTimeout("unix", instanceSocketPath(statePath), 2*time.Second)
	if err != nil {
		return false, nil
	}
	defer conn.Close()
	_ = conn.SetDeadline(time.Now().Add(5 * time.Second))
	if _, err := fmt.Fprintln(conn, cmd); err != nil {
		return false, nil
	}
	reply, _ := bufio.NewReader(conn).ReadString('\n')
	return strings.TrimSpace(reply) == "ok", nil
}
