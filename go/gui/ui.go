package main

import (
	"image"
	"image/color"
	"strings"
	"sync"
	"time"

	"gioui.org/app"
	"gioui.org/font"
	"gioui.org/io/key"
	"gioui.org/io/system"
	"gioui.org/layout"
	"gioui.org/op"
	"gioui.org/op/clip"
	"gioui.org/op/paint"
	"gioui.org/unit"
	"gioui.org/widget"
	"gioui.org/widget/material"

	"github.com/ChandanShakya/ncell-free-100mb-claim/go/internal/claim"
)

const (
	panelNone = iota
	panelAccounts
	panelHistory
	panelLogout
	panelSettings
)

const (
	dialogNone = iota
	dialogClose
	dialogDeleteAll
	dialogRemoveAccount
)

// ui is one window's state. A fresh ui is created each time the window
// (re)opens; app/settings/controller outlive it in the background.
type ui struct {
	ctrl  *controller
	win   *app.Window
	th    *material.Theme
	pal   palette
	str   uiStrings
	ops   op.Ops
	panel int
	// dialog is rendered instead of the main layout while open.
	dialog        int
	pendingAction string // "quit" | "background" once the user chose
	otpSent       bool
	showLogin     bool

	mu     sync.Mutex
	busy   bool
	msg    string
	msgErr bool

	number, labelEd, otp widget.Editor
	watch                widget.Bool
	remember             widget.Bool
	alsoHistory          widget.Bool
	histList             widget.List
	acctList             widget.List

	sendOTP, verify, diffNum, claimBtn, checkBtn, claimAllBtn widget.Clickable
	addAccount, backBtn, langBtn                              widget.Clickable
	footAccounts, footHistory, footLogout, footSettings       widget.Clickable
	footQuit                                                  widget.Clickable
	logoutTokens, removeAcc, logoutAll                        widget.Clickable
	dlgPrimary, dlgSecondary, dlgCancel                       widget.Clickable
	optCloseAsk, optCloseQuit, optCloseBg                     widget.Clickable
	optThemeAuto, optThemeLight, optThemeDark                 widget.Clickable
	optLangEn, optLangNe                                      widget.Clickable
	switchBtns, removeBtns                                    map[string]*widget.Clickable
}

func newUI(ctrl *controller, win *app.Window) *ui {
	u := &ui{
		ctrl: ctrl, win: win, th: ctrl.theme,
		switchBtns: map[string]*widget.Clickable{},
		removeBtns: map[string]*widget.Clickable{},
	}
	u.number.SingleLine = true
	u.number.Submit = true
	u.number.InputHint = key.HintTelephone
	u.labelEd.SingleLine = true
	u.labelEd.Submit = true
	u.otp.SingleLine = true
	u.otp.Submit = true
	u.otp.InputHint = key.HintNumeric
	u.histList.Axis = layout.Vertical
	u.acctList.Axis = layout.Vertical
	if ctrl.lastMsg != "" {
		u.msg = ctrl.lastMsg
	}
	return u
}

// runWindow shows one window and blocks until it is destroyed. It
// returns what closing meant: "quit" (stop everything) or "background"
// (keep the process and watch alive, window gone).
func runWindow(ctrl *controller) string {
	win := new(app.Window)
	win.Option(
		app.Title(stringsFor(ctrl.settings.Lang).Title),
		app.Size(unit.Dp(420), unit.Dp(640)),
		app.MinSize(unit.Dp(420), unit.Dp(640)),
		app.MaxSize(unit.Dp(420), unit.Dp(640)),
	)
	u := newUI(ctrl, win)
	ctrl.setWindow(win)
	defer ctrl.setWindow(nil)

	// Periodic refresh so watch claims / date rollover show up.
	done := make(chan struct{})
	defer close(done)
	go func() {
		ticker := time.NewTicker(10 * time.Second)
		defer ticker.Stop()
		for {
			select {
			case <-done:
				return
			case <-ticker.C:
				win.Invalidate()
			}
		}
	}()

	action := "quit"
	for {
		switch e := win.Event().(type) {
		case *app.ClosingEvent:
			switch {
			case ctrl.forceQuit.Load():
				action = "quit"
			case u.pendingAction != "":
				action = u.pendingAction
			case ctrl.settings.CloseAction == claim.CloseQuit:
				action = "quit"
			case ctrl.settings.CloseAction == claim.CloseBackground:
				action = "background"
			default: // ask every time (default)
				e.Abort()
				u.dialog = dialogClose
				win.Invalidate()
			}
		case app.DestroyEvent:
			return action
		case app.FrameEvent:
			gtx := app.NewContext(&u.ops, e)
			u.layout(gtx)
			e.Frame(gtx.Ops)
		}
	}
}

func (u *ui) setMsg(msg string, isErr bool) {
	u.mu.Lock()
	u.msg, u.msgErr = msg, isErr
	u.mu.Unlock()
	u.ctrl.lastMsg = msg
	if u.win != nil {
		u.win.Invalidate()
	}
}

func (u *ui) isBusy() bool {
	u.mu.Lock()
	defer u.mu.Unlock()
	return u.busy
}

// do runs fn off the UI thread with a busy/disabled state. Network
// calls must go through here so the window never freezes.
func (u *ui) do(fn func() (string, error), after func()) {
	u.mu.Lock()
	if u.busy {
		u.mu.Unlock()
		return
	}
	u.busy = true
	u.mu.Unlock()
	u.win.Invalidate()
	go func() {
		msg, err := fn()
		u.mu.Lock()
		u.busy = false
		u.mu.Unlock()
		if after != nil && err == nil {
			after()
		}
		if err != nil {
			u.setMsg(err.Error(), true)
		} else if msg != "" {
			u.setMsg(msg, false)
		} else {
			u.win.Invalidate()
		}
	}()
}

func (u *ui) layout(gtx layout.Context) layout.Dimensions {
	u.str = stringsFor(u.ctrl.settings.Lang)
	u.pal = paletteFor(u.ctrl.settings.Theme, u.ctrl.osDark)
	applyPalette(u.th, u.pal)
	paint.Fill(gtx.Ops, u.pal.bg)

	if u.dialog != dialogNone {
		return u.layoutDialog(gtx)
	}
	snap := u.ctrl.app.Snapshot()
	busy := u.isBusy()
	u.handleClicks(gtx, snap, busy)

	inset := layout.Inset{Top: unit.Dp(20), Bottom: unit.Dp(16), Left: unit.Dp(24), Right: unit.Dp(24)}
	return inset.Layout(gtx, func(gtx layout.Context) layout.Dimensions {
		return layout.Flex{Axis: layout.Vertical}.Layout(gtx,
			layout.Rigid(func(gtx layout.Context) layout.Dimensions { return u.header(gtx, snap, busy) }),
			layout.Rigid(spacer(16)),
			layout.Rigid(func(gtx layout.Context) layout.Dimensions {
				if u.showLogin || snap.Active == nil || !snap.Active.LoggedIn {
					return u.loginForm(gtx, busy)
				}
				return u.loggedIn(gtx, snap, busy)
			}),
			layout.Rigid(spacer(12)),
			layout.Rigid(func(gtx layout.Context) layout.Dimensions { return u.message(gtx) }),
			layout.Flexed(1, func(gtx layout.Context) layout.Dimensions {
				return u.panelArea(gtx, snap, busy)
			}),
			layout.Rigid(func(gtx layout.Context) layout.Dimensions { return u.divider(gtx) }),
			layout.Rigid(spacer(8)),
			layout.Rigid(func(gtx layout.Context) layout.Dimensions { return u.footer(gtx) }),
		)
	})
}

// hFlexSpacer/vFlexSpacer fill the space a Flexed child is allocated
// along the flex axis only.
func hFlexSpacer(gtx layout.Context) layout.Dimensions {
	return layout.Dimensions{Size: image.Pt(gtx.Constraints.Max.X, 0)}
}

func vFlexSpacer(gtx layout.Context) layout.Dimensions {
	return layout.Dimensions{Size: image.Pt(0, gtx.Constraints.Max.Y)}
}

func spacer(dp int) layout.Widget {
	return func(gtx layout.Context) layout.Dimensions {
		return layout.Dimensions{Size: image.Pt(0, gtx.Dp(unit.Dp(dp)))}
	}
}

func (u *ui) divider(gtx layout.Context) layout.Dimensions {
	h := gtx.Dp(unit.Dp(1))
	paint.FillShape(gtx.Ops, u.pal.border, clip.Rect{Max: image.Pt(gtx.Constraints.Max.X, h)}.Op())
	return layout.Dimensions{Size: image.Pt(gtx.Constraints.Max.X, h)}
}

func (u *ui) label(gtx layout.Context, size unit.Sp, col color.NRGBA, text string, bold bool) layout.Dimensions {
	st := material.Label(u.th, size, text)
	st.Color = col
	if bold {
		st.Font.Weight = font.Bold
	}
	return st.Layout(gtx)
}

func (u *ui) primaryBtn(gtx layout.Context, btn *widget.Clickable, text string, enabled bool) layout.Dimensions {
	st := material.Button(u.th, btn, text)
	st.Background = u.pal.accent
	st.Color = u.pal.onAccent
	st.CornerRadius = unit.Dp(8)
	st.Inset = layout.Inset{Top: unit.Dp(11), Bottom: unit.Dp(11), Left: unit.Dp(16), Right: unit.Dp(16)}
	if !enabled {
		st.Background = u.pal.border
		st.Color = u.pal.muted
	}
	return st.Layout(gtx)
}

func (u *ui) textBtn(gtx layout.Context, btn *widget.Clickable, text string, col color.NRGBA) layout.Dimensions {
	st := material.Button(u.th, btn, text)
	st.Background = color.NRGBA{} // transparent: plain text action
	st.Color = col
	st.CornerRadius = unit.Dp(6)
	st.Inset = layout.Inset{Top: unit.Dp(6), Bottom: unit.Dp(6), Left: unit.Dp(8), Right: unit.Dp(8)}
	st.TextSize = unit.Sp(14)
	return st.Layout(gtx)
}

// textBtnLeft is a text button that doesn't stretch to full width
// (material buttons center their label when stretched).
func (u *ui) textBtnLeft(gtx layout.Context, btn *widget.Clickable, text string, col color.NRGBA) layout.Dimensions {
	return layout.Flex{Axis: layout.Horizontal}.Layout(gtx,
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.textBtn(gtx, btn, text, col)
		}),
		layout.Flexed(1, hFlexSpacer),
	)
}

func (u *ui) editor(gtx layout.Context, ed *widget.Editor, hint string) layout.Dimensions {
	border := clip.UniformRRect(image.Rectangle{Max: image.Pt(gtx.Constraints.Max.X, gtx.Dp(unit.Dp(44)))}, gtx.Dp(unit.Dp(8)))
	paint.FillShape(gtx.Ops, u.pal.border, border.Op(gtx.Ops))
	inner := layout.Inset{Top: unit.Dp(1), Bottom: unit.Dp(1), Left: unit.Dp(1), Right: unit.Dp(1)}
	dims := inner.Layout(gtx, func(gtx layout.Context) layout.Dimensions {
		bg := clip.UniformRRect(image.Rectangle{Max: gtx.Constraints.Max}, gtx.Dp(unit.Dp(7)))
		paint.FillShape(gtx.Ops, u.pal.bg, bg.Op(gtx.Ops))
		pad := layout.Inset{Top: unit.Dp(10), Bottom: unit.Dp(10), Left: unit.Dp(12), Right: unit.Dp(12)}
		return pad.Layout(gtx, func(gtx layout.Context) layout.Dimensions {
			st := material.Editor(u.th, ed, hint)
			st.Color = u.pal.fg
			st.HintColor = u.pal.muted
			st.TextSize = unit.Sp(16)
			return st.Layout(gtx)
		})
	})
	dims.Size = image.Pt(gtx.Constraints.Max.X, gtx.Dp(unit.Dp(44)))
	return dims
}

func (u *ui) header(gtx layout.Context, snap claim.Snapshot, busy bool) layout.Dimensions {
	return layout.Flex{Axis: layout.Vertical}.Layout(gtx,
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return layout.Flex{Axis: layout.Horizontal, Alignment: layout.Middle}.Layout(gtx,
				layout.Rigid(func(gtx layout.Context) layout.Dimensions {
					return u.label(gtx, unit.Sp(20), u.pal.fg, u.str.Title, true)
				}),
				layout.Flexed(1, hFlexSpacer),
				layout.Rigid(func(gtx layout.Context) layout.Dimensions {
					other := "नेपाली"
					if u.ctrl.settings.Lang == "ne" {
						other = "English"
					}
					return u.textBtn(gtx, &u.langBtn, other, u.pal.accent)
				}),
			)
		}),
		layout.Rigid(spacer(6)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.label(gtx, unit.Sp(14), u.pal.muted, u.statusLine(snap, busy), false)
		}),
		layout.Rigid(spacer(12)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions { return u.divider(gtx) }),
	)
}

func (u *ui) statusLine(snap claim.Snapshot, busy bool) string {
	if busy {
		return u.str.Working
	}
	parts := []string{snap.Date}
	if snap.Active != nil && snap.Active.LoggedIn {
		who := snap.Active.Masked
		if snap.Active.Label != "" {
			who = snap.Active.Label + " · " + who
		}
		claimed := u.str.NotClaimed
		if snap.Active.ClaimedToday {
			claimed = u.str.ClaimedToday
		}
		parts = append(parts, u.str.LoggedIn+" · "+who, claimed)
	} else {
		parts = append(parts, u.str.NotLoggedIn)
	}
	return strings.Join(parts, "  ·  ")
}

func (u *ui) loginForm(gtx layout.Context, busy bool) layout.Dimensions {
	children := []layout.FlexChild{
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.label(gtx, unit.Sp(13), u.pal.muted, u.str.Warning, false)
		}),
		layout.Rigid(spacer(16)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.label(gtx, unit.Sp(13), u.pal.muted, u.str.Number, false)
		}),
		layout.Rigid(spacer(4)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.editor(gtx, &u.number, "98XXXXXXXX")
		}),
		layout.Rigid(spacer(12)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.label(gtx, unit.Sp(13), u.pal.muted, u.str.Label, false)
		}),
		layout.Rigid(spacer(4)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.editor(gtx, &u.labelEd, u.str.LabelHint)
		}),
		layout.Rigid(spacer(16)),
	}
	if !u.otpSent {
		children = append(children, layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.primaryBtn(gtx, &u.sendOTP, u.str.SendOTP, !busy)
		}))
	} else {
		children = append(children,
			layout.Rigid(func(gtx layout.Context) layout.Dimensions {
				return u.label(gtx, unit.Sp(13), u.pal.muted, u.str.OTP, false)
			}),
			layout.Rigid(spacer(4)),
			layout.Rigid(func(gtx layout.Context) layout.Dimensions {
				return u.editor(gtx, &u.otp, "123456")
			}),
			layout.Rigid(spacer(16)),
			layout.Rigid(func(gtx layout.Context) layout.Dimensions {
				return u.primaryBtn(gtx, &u.verify, u.str.Verify, !busy)
			}),
			layout.Rigid(spacer(4)),
			layout.Rigid(func(gtx layout.Context) layout.Dimensions {
				return u.textBtnLeft(gtx, &u.diffNum, u.str.DifferentNum, u.pal.accent)
			}),
		)
	}
	if u.showLogin {
		children = append(children,
			layout.Rigid(spacer(4)),
			layout.Rigid(func(gtx layout.Context) layout.Dimensions {
				return u.textBtnLeft(gtx, &u.backBtn, "← "+u.str.Back, u.pal.muted)
			}),
		)
	}
	return layout.Flex{Axis: layout.Vertical}.Layout(gtx, children...)
}

func (u *ui) loggedIn(gtx layout.Context, snap claim.Snapshot, busy bool) layout.Dimensions {
	children := []layout.FlexChild{
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.primaryBtn(gtx, &u.claimBtn, u.str.Claim, !busy)
		}),
		layout.Rigid(spacer(8)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return layout.Flex{Axis: layout.Horizontal}.Layout(gtx,
				layout.Rigid(func(gtx layout.Context) layout.Dimensions {
					return u.textBtn(gtx, &u.checkBtn, u.str.Check, u.pal.accent)
				}),
				layout.Rigid(func(gtx layout.Context) layout.Dimensions {
					return u.textBtn(gtx, &u.claimAllBtn, u.str.ClaimAll, u.pal.accent)
				}),
			)
		}),
		layout.Rigid(spacer(8)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			st := material.CheckBox(u.th, &u.watch, u.str.Watch)
			st.Color = u.pal.fg
			st.IconColor = u.pal.accent
			st.TextSize = unit.Sp(14)
			return st.Layout(gtx)
		}),
	}
	if snap.Pack != "" || snap.LastCheck != "" {
		info := ""
		if snap.Pack != "" {
			info = u.str.Pack + ": " + snap.Pack
		}
		if snap.LastCheck != "" {
			if info != "" {
				info += "  ·  "
			}
			info += u.str.LastCheck + " " + snap.LastCheck
		}
		children = append(children,
			layout.Rigid(spacer(8)),
			layout.Rigid(func(gtx layout.Context) layout.Dimensions {
				return u.label(gtx, unit.Sp(13), u.pal.muted, info, false)
			}),
		)
	}
	return layout.Flex{Axis: layout.Vertical}.Layout(gtx, children...)
}

func (u *ui) message(gtx layout.Context) layout.Dimensions {
	u.mu.Lock()
	msg, isErr := u.msg, u.msgErr
	u.mu.Unlock()
	if msg == "" {
		return layout.Dimensions{Size: image.Pt(gtx.Constraints.Max.X, gtx.Dp(unit.Dp(20)))}
	}
	col := u.pal.fg
	if isErr {
		col = u.pal.danger
	}
	return u.label(gtx, unit.Sp(14), col, msg, false)
}

func (u *ui) footer(gtx layout.Context) layout.Dimensions {
	item := func(btn *widget.Clickable, text string, panel int) layout.FlexChild {
		return layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			col := u.pal.muted
			if u.panel == panel && panel != panelNone {
				col = u.pal.accent
			}
			return u.textBtn(gtx, btn, text, col)
		})
	}
	return layout.Flex{Axis: layout.Horizontal, Alignment: layout.Middle}.Layout(gtx,
		item(&u.footAccounts, u.str.Accounts, panelAccounts),
		item(&u.footHistory, u.str.History, panelHistory),
		item(&u.footLogout, u.str.Logout, panelLogout),
		item(&u.footSettings, u.str.Settings, panelSettings),
		layout.Flexed(1, hFlexSpacer),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.textBtn(gtx, &u.footQuit, u.str.Quit, u.pal.muted)
		}),
	)
}

func (u *ui) panelArea(gtx layout.Context, snap claim.Snapshot, busy bool) layout.Dimensions {
	switch u.panel {
	case panelAccounts:
		return u.accountsPanel(gtx, snap, busy)
	case panelHistory:
		return u.historyPanel(gtx, snap)
	case panelLogout:
		return u.logoutPanel(gtx, snap, busy)
	case panelSettings:
		return u.settingsPanel(gtx)
	default:
		return layout.Dimensions{Size: gtx.Constraints.Max}
	}
}

func (u *ui) accountsPanel(gtx layout.Context, snap claim.Snapshot, busy bool) layout.Dimensions {
	return layout.Flex{Axis: layout.Vertical}.Layout(gtx,
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.textBtnLeft(gtx, &u.addAccount, "+ "+u.str.AddAccount, u.pal.accent)
		}),
		layout.Rigid(spacer(4)),
		layout.Flexed(1, func(gtx layout.Context) layout.Dimensions {
			if len(snap.Accounts) == 0 {
				return u.label(gtx, unit.Sp(14), u.pal.muted, u.str.NoAccounts, false)
			}
			return material.List(u.th, &u.acctList).Layout(gtx, len(snap.Accounts),
				func(gtx layout.Context, i int) layout.Dimensions {
					acc := snap.Accounts[i]
					name := acc.Masked
					if acc.Label != "" {
						name = acc.Label + " · " + name
					}
					if acc.Active {
						name = "● " + name
					}
					if acc.ClaimedToday {
						name += " ✓"
					}
					if !acc.LoggedIn {
						name += " (" + u.str.NotLoggedIn + ")"
					}
					sw := u.btnFor(u.switchBtns, acc.MSISDN)
					rm := u.btnFor(u.removeBtns, acc.MSISDN)
					return layout.Inset{Top: unit.Dp(4), Bottom: unit.Dp(4)}.Layout(gtx,
						func(gtx layout.Context) layout.Dimensions {
							return layout.Flex{Axis: layout.Horizontal, Alignment: layout.Middle}.Layout(gtx,
								layout.Flexed(1, func(gtx layout.Context) layout.Dimensions {
									return u.label(gtx, unit.Sp(14), u.pal.fg, name, acc.Active)
								}),
								layout.Rigid(func(gtx layout.Context) layout.Dimensions {
									if acc.Active {
										return layout.Dimensions{}
									}
									return u.textBtn(gtx, sw, u.str.Switch, u.pal.accent)
								}),
								layout.Rigid(func(gtx layout.Context) layout.Dimensions {
									return u.textBtn(gtx, rm, u.str.Remove, u.pal.danger)
								}),
							)
						})
				})
		}),
	)
}

func (u *ui) btnFor(m map[string]*widget.Clickable, key string) *widget.Clickable {
	if b, ok := m[key]; ok {
		return b
	}
	b := &widget.Clickable{}
	m[key] = b
	return b
}

func (u *ui) historyPanel(gtx layout.Context, snap claim.Snapshot) layout.Dimensions {
	if len(snap.History) == 0 {
		return u.label(gtx, unit.Sp(14), u.pal.muted, u.str.NoHistory, false)
	}
	lines := make([]string, len(snap.History))
	for i, line := range snap.History {
		lines[len(lines)-1-i] = line // newest first
	}
	return material.List(u.th, &u.histList).Layout(gtx, len(lines),
		func(gtx layout.Context, i int) layout.Dimensions {
			return layout.Inset{Top: unit.Dp(3), Bottom: unit.Dp(3)}.Layout(gtx,
				func(gtx layout.Context) layout.Dimensions {
					return u.label(gtx, unit.Sp(12), u.pal.muted, lines[i], false)
				})
		})
}

func (u *ui) logoutPanel(gtx layout.Context, snap claim.Snapshot, busy bool) layout.Dimensions {
	row := func(btn *widget.Clickable, text string, col color.NRGBA) layout.FlexChild {
		return layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.textBtnLeft(gtx, btn, text, col)
		})
	}
	children := []layout.FlexChild{}
	if snap.Active != nil && snap.Active.LoggedIn {
		children = append(children,
			row(&u.logoutTokens, u.str.LogoutTokens, u.pal.fg),
			row(&u.removeAcc, u.str.RemoveAccount, u.pal.fg),
		)
	} else if snap.Active != nil {
		children = append(children, row(&u.removeAcc, u.str.RemoveAccount, u.pal.fg))
	}
	children = append(children,
		layout.Rigid(spacer(8)),
		row(&u.logoutAll, u.str.LogoutAll, u.pal.danger),
	)
	return layout.Flex{Axis: layout.Vertical}.Layout(gtx, children...)
}

func (u *ui) settingsPanel(gtx layout.Context) layout.Dimensions {
	optLeft := func(btn *widget.Clickable, text string, selected bool) layout.FlexChild {
		return layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			mark := "○ "
			col := u.pal.muted
			if selected {
				mark = "● "
				col = u.pal.accent
			}
			return u.textBtnLeft(gtx, btn, mark+text, col)
		})
	}
	opt := func(btn *widget.Clickable, text string, selected bool) layout.FlexChild {
		return layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			mark := "○ "
			col := u.pal.muted
			if selected {
				mark = "● "
				col = u.pal.accent
			}
			return u.textBtn(gtx, btn, mark+text, col)
		})
	}
	s := u.ctrl.settings
	return layout.Flex{Axis: layout.Vertical}.Layout(gtx,
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.label(gtx, unit.Sp(13), u.pal.muted, u.str.CloseBehavior, true)
		}),
		optLeft(&u.optCloseAsk, u.str.AskEveryTime, s.CloseAction == claim.CloseAsk),
		optLeft(&u.optCloseQuit, u.str.QuitOnClose, s.CloseAction == claim.CloseQuit),
		optLeft(&u.optCloseBg, u.str.Background, s.CloseAction == claim.CloseBackground),
		layout.Rigid(spacer(10)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.label(gtx, unit.Sp(13), u.pal.muted, u.str.Theme, true)
		}),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return layout.Flex{Axis: layout.Horizontal}.Layout(gtx,
				opt(&u.optThemeAuto, u.str.Auto, s.Theme == "auto"),
				opt(&u.optThemeLight, u.str.Light, s.Theme == "light"),
				opt(&u.optThemeDark, u.str.Dark, s.Theme == "dark"),
			)
		}),
		layout.Rigid(spacer(10)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.label(gtx, unit.Sp(13), u.pal.muted, u.str.Language, true)
		}),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return layout.Flex{Axis: layout.Horizontal}.Layout(gtx,
				opt(&u.optLangEn, "English", s.Lang == "en"),
				opt(&u.optLangNe, "नेपाली", s.Lang == "ne"),
			)
		}),
		layout.Rigid(spacer(12)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.label(gtx, unit.Sp(12), u.pal.muted, u.str.BackgroundNote, false)
		}),
	)
}

// layoutDialog replaces the whole window while a dialog is open: one
// question, stacked answers, nothing else clickable.
func (u *ui) layoutDialog(gtx layout.Context) layout.Dimensions {
	u.handleDialogClicks(gtx)
	var title, body, primary string
	var secondary string
	switch u.dialog {
	case dialogClose:
		title, body = u.str.CloseTitle, u.str.CloseBody
		primary, secondary = u.str.KeepBackground, u.str.Quit
	case dialogDeleteAll:
		title, body = u.str.ConfirmTitle, u.str.DeleteAllBody
		primary = u.str.Delete
	case dialogRemoveAccount:
		title, body = u.str.ConfirmTitle, u.str.RemoveBody
		primary = u.str.Remove
	}
	children := []layout.FlexChild{
		layout.Flexed(1, vFlexSpacer),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.label(gtx, unit.Sp(18), u.pal.fg, title, true)
		}),
		layout.Rigid(spacer(10)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.label(gtx, unit.Sp(14), u.pal.muted, body, false)
		}),
		layout.Rigid(spacer(20)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.primaryBtn(gtx, &u.dlgPrimary, primary, true)
		}),
	}
	if secondary != "" {
		children = append(children,
			layout.Rigid(spacer(8)),
			layout.Rigid(func(gtx layout.Context) layout.Dimensions {
				st := material.Button(u.th, &u.dlgSecondary, secondary)
				st.Background = u.pal.border
				st.Color = u.pal.fg
				st.CornerRadius = unit.Dp(8)
				st.Inset = layout.Inset{Top: unit.Dp(11), Bottom: unit.Dp(11), Left: unit.Dp(16), Right: unit.Dp(16)}
				return st.Layout(gtx)
			}),
		)
	}
	if u.dialog == dialogClose {
		children = append(children,
			layout.Rigid(spacer(12)),
			layout.Rigid(func(gtx layout.Context) layout.Dimensions {
				st := material.CheckBox(u.th, &u.remember, u.str.Remember)
				st.Color = u.pal.fg
				st.IconColor = u.pal.accent
				st.TextSize = unit.Sp(14)
				return st.Layout(gtx)
			}),
		)
	}
	if u.dialog == dialogDeleteAll {
		children = append(children,
			layout.Rigid(spacer(12)),
			layout.Rigid(func(gtx layout.Context) layout.Dimensions {
				st := material.CheckBox(u.th, &u.alsoHistory, u.str.AlsoHistory)
				st.Color = u.pal.fg
				st.IconColor = u.pal.accent
				st.TextSize = unit.Sp(14)
				return st.Layout(gtx)
			}),
		)
	}
	children = append(children,
		layout.Rigid(spacer(8)),
		layout.Rigid(func(gtx layout.Context) layout.Dimensions {
			return u.textBtnLeft(gtx, &u.dlgCancel, u.str.Cancel, u.pal.muted)
		}),
		layout.Flexed(1, vFlexSpacer),
	)
	inset := layout.Inset{Top: unit.Dp(20), Bottom: unit.Dp(16), Left: unit.Dp(24), Right: unit.Dp(24)}
	return inset.Layout(gtx, func(gtx layout.Context) layout.Dimensions {
		return layout.Flex{Axis: layout.Vertical}.Layout(gtx, children...)
	})
}

func (u *ui) saveSettings() {
	_ = u.ctrl.settings.Save()
	u.win.Invalidate()
}

func (u *ui) handleDialogClicks(gtx layout.Context) {
	if u.dlgCancel.Clicked(gtx) {
		u.dialog = dialogNone
		u.win.Invalidate()
		return
	}
	switch u.dialog {
	case dialogClose:
		if u.dlgPrimary.Clicked(gtx) { // keep in background
			if u.remember.Value {
				u.ctrl.settings.CloseAction = claim.CloseBackground
				u.saveSettings()
			}
			u.pendingAction = "background"
			u.dialog = dialogNone
			u.win.Perform(system.ActionClose)
			u.win.Invalidate()
		}
		if u.dlgSecondary.Clicked(gtx) { // quit
			if u.remember.Value {
				u.ctrl.settings.CloseAction = claim.CloseQuit
				u.saveSettings()
			}
			u.pendingAction = "quit"
			u.dialog = dialogNone
			u.win.Perform(system.ActionClose)
			u.win.Invalidate()
		}
	case dialogDeleteAll:
		if u.dlgPrimary.Clicked(gtx) {
			deleteHistory := u.alsoHistory.Value
			u.dialog = dialogNone
			u.panel = panelNone
			u.showLogin = false
			u.otpSent = false
			u.do(func() (string, error) {
				return u.str.AllDeleted, u.ctrl.app.LogoutAll(deleteHistory)
			}, nil)
		}
	case dialogRemoveAccount:
		if u.dlgPrimary.Clicked(gtx) {
			u.dialog = dialogNone
			u.do(func() (string, error) {
				return u.str.AccountRemoved, u.ctrl.app.Logout(true)
			}, nil)
		}
	}
}

func (u *ui) handleClicks(gtx layout.Context, snap claim.Snapshot, busy bool) {
	app := u.ctrl.app
	settings := u.ctrl.settings

	if u.langBtn.Clicked(gtx) {
		if settings.Lang == "ne" {
			settings.Lang = "en"
		} else {
			settings.Lang = "ne"
		}
		u.saveSettings()
	}
	// Footer panels + quit.
	toggle := func(btn *widget.Clickable, panel int) {
		if btn.Clicked(gtx) {
			if u.panel == panel {
				u.panel = panelNone
			} else {
				u.panel = panel
			}
			u.win.Invalidate()
		}
	}
	toggle(&u.footAccounts, panelAccounts)
	toggle(&u.footHistory, panelHistory)
	toggle(&u.footLogout, panelLogout)
	toggle(&u.footSettings, panelSettings)
	if u.footQuit.Clicked(gtx) {
		u.pendingAction = "quit"
		u.win.Perform(system.ActionClose)
		u.win.Invalidate()
	}
	// Settings options.
	if u.optCloseAsk.Clicked(gtx) {
		settings.CloseAction = claim.CloseAsk
		u.saveSettings()
	}
	if u.optCloseQuit.Clicked(gtx) {
		settings.CloseAction = claim.CloseQuit
		u.saveSettings()
	}
	if u.optCloseBg.Clicked(gtx) {
		settings.CloseAction = claim.CloseBackground
		u.saveSettings()
	}
	if u.optThemeAuto.Clicked(gtx) {
		settings.Theme = "auto"
		u.saveSettings()
	}
	if u.optThemeLight.Clicked(gtx) {
		settings.Theme = "light"
		u.saveSettings()
	}
	if u.optThemeDark.Clicked(gtx) {
		settings.Theme = "dark"
		u.saveSettings()
	}
	if u.optLangEn.Clicked(gtx) {
		settings.Lang = "en"
		u.saveSettings()
	}
	if u.optLangNe.Clicked(gtx) {
		settings.Lang = "ne"
		u.saveSettings()
	}
	// Accounts panel.
	if u.addAccount.Clicked(gtx) {
		u.showLogin = true
		u.otpSent = false
		u.number.SetText("")
		u.labelEd.SetText("")
		u.win.Invalidate()
	}
	for msisdn, btn := range u.switchBtns {
		if btn.Clicked(gtx) && !busy {
			msisdn := msisdn
			u.do(func() (string, error) { return "", app.SwitchAccount(msisdn) }, func() {
				u.showLogin = false
			})
		}
	}
	for msisdn, btn := range u.removeBtns {
		if btn.Clicked(gtx) && !busy {
			msisdn := msisdn
			u.do(func() (string, error) {
				return u.str.AccountRemoved, app.RemoveAccount(msisdn)
			}, nil)
		}
	}
	// Logout panel.
	if u.logoutTokens.Clicked(gtx) && !busy {
		u.panel = panelNone
		u.do(func() (string, error) { return u.str.LoggedOut, app.Logout(false) }, nil)
	}
	if u.removeAcc.Clicked(gtx) && !busy {
		u.dialog = dialogRemoveAccount
		u.win.Invalidate()
	}
	if u.logoutAll.Clicked(gtx) && !busy {
		u.alsoHistory.Value = false
		u.dialog = dialogDeleteAll
		u.win.Invalidate()
	}
	// Watch toggle: SetWatch can wait on a running claim, so off-thread.
	if u.watch.Update(gtx) {
		on := u.watch.Value
		go app.SetWatch(on)
	} else if u.watch.Value != snap.Watch {
		u.watch.Value = snap.Watch
	}
	// Login / claim actions (network: always via do()).
	submitNumber := editorSubmitted(gtx, &u.number) || editorSubmitted(gtx, &u.labelEd)
	submitOTP := editorSubmitted(gtx, &u.otp)
	if (u.sendOTP.Clicked(gtx) || (submitNumber && !u.otpSent)) && !busy {
		number, label := u.number.Text(), u.labelEd.Text()
		u.do(func() (string, error) {
			return u.str.OTPSent, app.StartLogin(number, label)
		}, func() { u.otpSent = true })
	}
	if (u.verify.Clicked(gtx) || submitOTP) && !busy && u.otpSent {
		otp := u.otp.Text()
		u.do(func() (string, error) {
			if err := app.VerifyOTP(otp); err != nil {
				return "", err
			}
			return u.str.LoggedIn + " · " + claim.MaskMSISDN(app.Active().MSISDN), nil
		}, func() {
			u.otpSent = false
			u.showLogin = false
			u.otp.SetText("")
			u.number.SetText("")
			u.labelEd.SetText("")
		})
	}
	if u.diffNum.Clicked(gtx) {
		u.otpSent = false
		u.otp.SetText("")
		u.win.Invalidate()
	}
	if u.backBtn.Clicked(gtx) {
		u.showLogin = false
		u.otpSent = false
		u.win.Invalidate()
	}
	if u.claimBtn.Clicked(gtx) && !busy {
		u.do(func() (string, error) { return app.Claim(false) }, nil)
	}
	if u.checkBtn.Clicked(gtx) && !busy {
		u.do(func() (string, error) {
			info, err := app.Check()
			if err != nil {
				return "", err
			}
			return u.str.Pack + ": " + info, nil
		}, nil)
	}
	if u.claimAllBtn.Clicked(gtx) && !busy {
		u.do(func() (string, error) {
			return strings.Join(app.ClaimAll(false), "\n"), nil
		}, nil)
	}
}

func editorSubmitted(gtx layout.Context, ed *widget.Editor) bool {
	for {
		ev, ok := ed.Update(gtx)
		if !ok {
			return false
		}
		if _, isSubmit := ev.(widget.SubmitEvent); isSubmit {
			return true
		}
	}
}
