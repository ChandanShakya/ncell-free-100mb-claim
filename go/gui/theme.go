package main

import (
	"image/color"
	"os"
	"path/filepath"
	"runtime"

	"gioui.org/font"
	"gioui.org/font/gofont"
	"gioui.org/font/opentype"
	"gioui.org/text"
	"gioui.org/widget/material"
)

// Minimal palette: one accent, no gradients, no shadows.
type palette struct {
	bg, fg, muted, accent, onAccent, danger, border color.NRGBA
	dark                                            bool
}

var lightPalette = palette{
	bg:       color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0xff},
	fg:       color.NRGBA{R: 0x1a, G: 0x1a, B: 0x1a, A: 0xff},
	muted:    color.NRGBA{R: 0x66, G: 0x66, B: 0x66, A: 0xff},
	accent:   color.NRGBA{R: 0x5e, G: 0x35, B: 0xb1, A: 0xff},
	onAccent: color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0xff},
	danger:   color.NRGBA{R: 0xb3, G: 0x26, B: 0x1e, A: 0xff},
	border:   color.NRGBA{R: 0xe0, G: 0xe0, B: 0xe0, A: 0xff},
}

var darkPalette = palette{
	bg:       color.NRGBA{R: 0x12, G: 0x12, B: 0x12, A: 0xff},
	fg:       color.NRGBA{R: 0xed, G: 0xed, B: 0xed, A: 0xff},
	muted:    color.NRGBA{R: 0x9e, G: 0x9e, B: 0x9e, A: 0xff},
	accent:   color.NRGBA{R: 0x7e, G: 0x57, B: 0xc2, A: 0xff},
	onAccent: color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0xff},
	danger:   color.NRGBA{R: 0xf2, G: 0xb8, B: 0xb5, A: 0xff},
	border:   color.NRGBA{R: 0x2c, G: 0x2c, B: 0x2c, A: 0xff},
	dark:     true,
}

func paletteFor(themeSetting string, osDark bool) palette {
	switch themeSetting {
	case "light":
		return lightPalette
	case "dark":
		return darkPalette
	default: // auto: follow the OS where we can detect it
		if osDark {
			return darkPalette
		}
		return lightPalette
	}
}

// newTheme builds the material theme with system fonts when available
// (so नेपाली renders in a real Devanagari face), falling back to Gio's
// bundled Go fonts.
func newTheme() *material.Theme {
	th := material.NewTheme()
	faces := loadSystemFonts()
	if len(faces) == 0 {
		faces = gofont.Collection()
	}
	th.Shaper = text.NewShaper(text.WithCollection(faces))
	if len(faces) > 0 {
		th.Face = faces[0].Font.Typeface
	}
	return th
}

func applyPalette(th *material.Theme, p palette) {
	th.Palette.Bg = p.bg
	th.Palette.Fg = p.fg
	th.Palette.ContrastBg = p.accent
	th.Palette.ContrastFg = p.onAccent
}

// systemFontCandidates lists regular/bold UI fonts plus a Devanagari
// face per OS. Missing files are skipped.
func systemFontCandidates() []string {
	switch runtime.GOOS {
	case "windows":
		win := os.Getenv("WINDIR")
		if win == "" {
			win = `C:\Windows`
		}
		dir := filepath.Join(win, "Fonts")
		return []string{
			filepath.Join(dir, "segoeui.ttf"),
			filepath.Join(dir, "segoeuib.ttf"),
			filepath.Join(dir, "Nirmala.ttc"),
			filepath.Join(dir, "nirmala.ttc"),
			filepath.Join(dir, "mangal.ttf"),
			filepath.Join(dir, "mangalb.ttf"),
		}
	case "darwin":
		return []string{
			"/System/Library/Fonts/SFNS.ttf",
			"/System/Library/Fonts/Helvetica.ttc",
			"/System/Library/Fonts/KohinoorDevanagari.ttc",
			"/System/Library/Fonts/Supplemental/KohinoorDevanagari.ttc",
			"/Library/Fonts/NotoSansDevanagari-Regular.ttf",
		}
	default: // linux and other unix
		return []string{
			"/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
			"/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
			"/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf",
			"/usr/share/fonts/truetype/noto/NotoSansDevanagari-Bold.ttf",
			"/usr/share/fonts/noto/NotoSans-Regular.ttf",
			"/usr/share/fonts/noto/NotoSansDevanagari-Regular.ttf",
			"/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
			"/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
			"/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
			"/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
		}
	}
}

func loadSystemFonts() []font.FontFace {
	var faces []font.FontFace
	for _, path := range systemFontCandidates() {
		data, err := os.ReadFile(path)
		if err != nil {
			continue
		}
		// ParseCollection handles both single .ttf and .ttc files.
		collection, err := opentype.ParseCollection(data)
		if err == nil {
			faces = append(faces, collection...)
		}
	}
	return faces
}
