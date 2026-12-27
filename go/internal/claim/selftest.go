package claim

import (
	"encoding/json"
	"fmt"
	"os"
)

// RunSelfTest runs offline matcher checks (no network, no state).
// Returns process exit code: 0 pass, 1 fail.
func RunSelfTest(fixturesPath string) int {
	checks, failures := SelfTestChecks(fixturesPath)
	for _, f := range failures {
		fmt.Fprintln(os.Stderr, "FAIL:", f)
	}
	if len(failures) > 0 {
		fmt.Fprintf(os.Stderr, "Self-test FAILED (%d/%d checks failed)\n", len(failures), checks)
		return 1
	}
	fmt.Printf("Self-test passed (%d checks, offline, no network)\n", checks)
	return 0
}

func testPack(code string, mutate func(map[string]any)) map[string]any {
	pkg := map[string]any{
		"ncellName":            "Daily Free 100MB",
		"categoryName":         "DATA & VOICE",
		"displayInfo":          map[string]any{"displayName": "Daily Free 100MB", "description": ""},
		"productOfferingPrice": map[string]any{"price": "0"},
		"techInfo":             map[string]any{"subscriptionCode": code, "validity": "1", "validityUom": "DAY"},
		"accounts":             []any{map[string]any{"accountType": "DATA", "amount": "100", "amountUom": "MB"}},
	}
	if mutate != nil {
		mutate(pkg)
	}
	return pkg
}

func SelfTestChecks(fixturesPath string) (int, []string) {
	var failures []string
	checks := 0
	check := func(name string, ok bool) {
		checks++
		if !ok {
			failures = append(failures, name)
		}
	}
	one := func(pkg map[string]any) *Catalog { return &Catalog{Packages: []map[string]any{pkg}} }
	matched := func(cat *Catalog) bool { p, _, _ := FindFreePack(cat); return p != nil }

	check("basic match", matched(one(testPack("FREE100", nil))))
	check("numeric zero price", matched(one(testPack("FREE100", func(p map[string]any) {
		p["productOfferingPrice"] = map[string]any{"price": float64(0)}
	}))))
	check("missing price", !matched(one(testPack("NOPRICE", func(p map[string]any) { delete(p, "productOfferingPrice") }))))
	check("blank price", !matched(one(testPack("BLANK", func(p map[string]any) {
		p["productOfferingPrice"] = map[string]any{"price": ""}
	}))))
	check("paid pack", !matched(one(testPack("PAID", func(p map[string]any) {
		p["productOfferingPrice"] = map[string]any{"price": "10"}
	}))))
	check("wrong validity", !matched(one(testPack("WEEK", func(p map[string]any) {
		p["techInfo"].(map[string]any)["validity"] = "7"
	}))))
	check("wrong data amount", !matched(one(testPack("BIG", func(p map[string]any) {
		p["accounts"] = []any{map[string]any{"accountType": "DATA", "amount": "200", "amountUom": "MB"}}
	}))))
	check("missing code", !matched(one(testPack("", nil))))
	check("best offer text match", matched(&Catalog{BestOffers: []map[string]any{testPack("BEST100", func(p map[string]any) {
		p["ncellName"] = "Daily Free Data"
		p["categoryName"] = "Best Offer"
		p["displayInfo"] = map[string]any{"displayName": "Daily Free Data", "description": "Get 100MB free data for today"}
		p["techInfo"] = map[string]any{"subscriptionCode": "BEST100", "validity": "1 DAY", "validityUom": ""}
		delete(p, "accounts")
	})}}))
	check("1000MB text no match", !matched(one(testPack("TEXT1000", func(p map[string]any) {
		p["ncellName"] = "Daily Data"
		p["displayInfo"] = map[string]any{"displayName": "Daily Data", "description": "1000MB for a day"}
		delete(p, "accounts")
	}))))
	check("structured validity hours object", matched(one(testPack("STRUCT24", func(p map[string]any) {
		p["ncellName"] = "Free Data"
		p["displayInfo"] = map[string]any{"displayName": "Free Data", "description": "100MB"}
		p["techInfo"] = map[string]any{"subscriptionCode": "STRUCT24", "validity": map[string]any{"duration": float64(24), "unit": "hours"}, "validityUom": ""}
		delete(p, "accounts")
	}))))
	check("title 100MB description 50MB no match", !matched(one(testPack("CONFLICT", func(p map[string]any) {
		p["ncellName"] = "Free 100MB Daily"
		p["displayInfo"] = map[string]any{"displayName": "Free 100MB Daily", "description": "50MB"}
		delete(p, "accounts")
	}))))
	dedupe := &Catalog{
		Packages:   []map[string]any{testPack("FREE100", nil)},
		BestOffers: []map[string]any{testPack("FREE100", nil)},
	}
	check("dedupe same pack", matched(dedupe))
	_, _, tied := FindFreePack(&Catalog{Packages: []map[string]any{testPack("A100", nil), testPack("B100", nil)}})
	check("tie claims nothing", tied)

	// Subscribe body exact fields.
	state := &Account{MSISDN: "9800000000", DeviceID: "0123456789abcdef"}
	body, err := SubscribeBody(state, testPack("FREE100", nil))
	check("subscribe body builds", err == nil)
	if err == nil {
		summary := body["productSubscriptionSummaryRequest"].(map[string]any)
		header := body["requestHeader"].(map[string]any)
		check("subscribe code", summary["subscriptionCode"] == "FREE100")
		check("subscribe price stays catalog 0", summary["productPrice"] == "0")
		check("subscribe medium/linkId", summary["medium"] == "APP" && summary["linkId"] == "0000000000000000")
		check("subscribe action", header["action"] == "SUBSCRIBE")
		check("subscribe appVersion", header["appVersion"] == appVersion)
	}
	_, err = SubscribeBody(state, testPack("PAID", func(p map[string]any) {
		p["productOfferingPrice"] = map[string]any{"price": "10"}
	}))
	check("subscribe refuses paid pack", err != nil)

	// Shared fixtures, when available (repo checkout / CI).
	if fixturesPath != "" {
		if data, err := os.ReadFile(fixturesPath); err == nil {
			var fx struct {
				Cases []struct {
					Name    string `json:"name"`
					Catalog struct {
						AvailablePackages []map[string]any `json:"availablePackages"`
						BestOffers        []map[string]any `json:"bestOffers"`
					} `json:"catalog"`
					Expected struct {
						MatchCode *string `json:"matchCode"`
						Tied      bool    `json:"tied"`
					} `json:"expected"`
				} `json:"cases"`
			}
			if err := json.Unmarshal(data, &fx); err != nil {
				check("fixtures parse", false)
			} else {
				for _, tc := range fx.Cases {
					pack, _, tied := FindFreePack(&Catalog{Packages: tc.Catalog.AvailablePackages, BestOffers: tc.Catalog.BestOffers})
					ok := tied == tc.Expected.Tied
					if tc.Expected.MatchCode == nil {
						ok = ok && pack == nil
					} else {
						ok = ok && pack != nil && SubscriptionCode(pack) == *tc.Expected.MatchCode
					}
					check("fixture "+tc.Name, ok)
				}
			}
		}
	}
	return checks, failures
}
