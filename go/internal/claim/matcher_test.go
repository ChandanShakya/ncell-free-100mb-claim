package claim

import "testing"

func TestSelfTestChecks(t *testing.T) {
	checks, failures := SelfTestChecks("../../../shared/matcher-fixtures.json")
	if len(failures) > 0 {
		t.Fatalf("%d/%d checks failed: %v", len(failures), checks, failures)
	}
	if checks < 30 {
		t.Fatalf("expected at least 30 checks incl fixtures, got %d", checks)
	}
}

func TestNormalizeAndMask(t *testing.T) {
	if n, err := NormalizeMSISDN("+977 98000-00000"); err != nil || n != "9800000000" {
		t.Fatalf("normalize: %q %v", n, err)
	}
	if MaskMSISDN("9800000000") != "98******00" {
		t.Fatal("mask")
	}
}
