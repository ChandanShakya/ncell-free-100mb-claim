package claim

import (
	"fmt"
	"math"
	"regexp"
	"sort"
	"strconv"
	"strings"
)

// JSON helpers mirroring the Python reference.

func asMap(v any) map[string]any {
	m, _ := v.(map[string]any)
	return m
}

func asList(v any) []any {
	l, _ := v.([]any)
	return l
}

func strField(obj map[string]any, key string) string {
	if obj == nil {
		return ""
	}
	v, ok := obj[key]
	if !ok || v == nil {
		return ""
	}
	var text string
	switch t := v.(type) {
	case string:
		text = strings.TrimSpace(t)
	case float64:
		if t == math.Trunc(t) && math.Abs(t) < 1e15 {
			text = strconv.FormatInt(int64(t), 10)
		} else {
			text = strconv.FormatFloat(t, 'f', -1, 64)
		}
	case bool:
		if t {
			text = "true"
		} else {
			text = "false"
		}
	default:
		text = strings.TrimSpace(fmt.Sprint(v))
	}
	if strings.EqualFold(text, "null") {
		return ""
	}
	return text
}

func toFloat(v any) (float64, bool) {
	switch t := v.(type) {
	case float64:
		if math.IsNaN(t) || math.IsInf(t, 0) {
			return 0, false
		}
		return t, true
	case string:
		n, err := strconv.ParseFloat(strings.TrimSpace(t), 64)
		if err != nil || math.IsNaN(n) || math.IsInf(n, 0) {
			return 0, false
		}
		return n, true
	default:
		return 0, false
	}
}

func toIntLike(v any) int64 {
	if n, ok := toFloat(v); ok {
		return int64(n)
	}
	return 0
}

func parseLongID(v any) (int64, bool) {
	switch t := v.(type) {
	case float64:
		return int64(t), true
	case string:
		n, err := strconv.ParseInt(strings.TrimSpace(t), 10, 64)
		return n, err == nil
	default:
		return 0, false
	}
}

// Catalog fetch (port of AccountApi.FetchAllPlans + normalizeBestOffer).

func (c *Client) bestOffers() ([]any, error) {
	body := map[string]any{
		"queryCampingDto": map[string]any{
			"campaignStatus": "", "campaignType": "NA", "channel": "sca",
			"msisdn": c.Account.MSISDN, "sortCriteria": "price", "isDescending": false,
		},
		"requestHeader": requestHeader(c.Account.MSISDN, "CAMPAIGN", c.Account.DeviceID),
	}
	payload, err := c.postChecked("/v1.0/campaignmgt/campaigns/query/v2", body, c.Account.AccessToken)
	if err != nil {
		return nil, err
	}
	offers, ok := payload["subscriberEligibleCampaigns"].([]any)
	if !ok {
		return nil, fmt.Errorf("Best Offers response had no subscriberEligibleCampaigns list")
	}
	return offers, nil
}

func (c *Client) queryCategories() ([]any, error) {
	body := map[string]any{
		"requestHeader": requestHeader(c.Account.MSISDN, "SHOP", c.Account.DeviceID),
		"roaming":       false,
	}
	payload, err := c.postChecked("/v1.0/query/category", body, c.Account.AccessToken)
	if err != nil {
		return nil, err
	}
	cats, ok := payload["categoryList"].([]any)
	if !ok {
		return nil, fmt.Errorf("category response had no categoryList")
	}
	return cats, nil
}

func (c *Client) categoryPlans(categoryID int64) ([]any, error) {
	body := map[string]any{
		"languageCode":  "1",
		"keyword":       "",
		"pageableDto":   map[string]any{"pageNumber": 0, "pageSize": 100},
		"sortby":        map[string]any{"name": "price", "isDescending": false},
		"categoryId":    categoryID,
		"msisdn":        c.Account.MSISDN,
		"requestHeader": requestHeader(c.Account.MSISDN, "SHOP", c.Account.DeviceID),
	}
	payload, err := c.postChecked("/v1.0/product/category-plans", body, c.Account.AccessToken)
	if err != nil {
		return nil, err
	}
	if plans, ok := payload["availablePackages"].([]any); ok {
		return plans, nil
	}
	return nil, nil
}

func normalizeBestOffer(campaign map[string]any, codeToID map[string]string) map[string]any {
	var params []map[string]any
	if actions := asMap(campaign["actions"]); actions != nil {
		for _, p := range asList(actions["params"]) {
			if pm := asMap(p); pm != nil {
				params = append(params, pm)
			}
		}
	}
	subCode := ""
	for _, p := range params {
		if strField(p, "name") == "optin_store_r_id" {
			subCode = strField(p, "value")
			break
		}
	}
	if subCode == "" && len(params) > 0 {
		subCode = strField(params[0], "value")
	}
	if subCode == "" {
		subCode = strField(campaign, "subscriptionCode")
	}
	offerID := codeToID[subCode]
	if offerID == "" {
		offerID = strField(campaign, "offerId")
	}
	price := ""
	if raw, ok := campaign["price"].(float64); ok {
		price = fmt.Sprintf("%.2f", raw)
	} else if campaign["price"] != nil {
		price = strings.TrimSpace(fmt.Sprint(campaign["price"]))
	}
	validity := strField(campaign, "resourceValidity")
	if validity == "" {
		validity = strings.TrimSpace(strField(campaign, "validity") + " " + strField(campaign, "validityUom"))
	}
	// Structured validity object, e.g. {"duration":24,"unit":"hours"}.
	if vm := asMap(campaign["validity"]); vm != nil && validity == "" {
		validity = strings.TrimSpace(strField(vm, "duration") + " " + strField(vm, "unit"))
	}
	name := strField(campaign, "offerName")
	if name == "" {
		name = strField(campaign, "campaignName")
	}
	desc := strField(campaign, "description")
	if desc == "" {
		desc = strField(campaign, "subscriberOfferMessage")
	}
	normalized := map[string]any{
		"id":                   offerID,
		"ncellName":            name,
		"categoryName":         "Best Offer",
		"displayInfo":          map[string]any{"displayName": name, "description": desc, "offerName": "Best Offer"},
		"productOfferingPrice": map[string]any{"price": price, "priceUom": "NPR"},
		"techInfo":             map[string]any{"subscriptionCode": subCode, "validity": validity, "validityUom": ""},
	}
	if end := strField(campaign, "campaignEndDate"); end != "" {
		normalized["campaignEndDate"] = end
	}
	if dl := toIntLike(campaign["dailyLimit"]); dl > 0 {
		normalized["dailyLimit"] = dl
	}
	return normalized
}

type Catalog struct {
	BestOffers []map[string]any
	Packages   []map[string]any
}

func (c *Client) FetchAllPlans() (*Catalog, error) {
	categories, err := c.queryCategories()
	if err != nil {
		return nil, err
	}
	type target struct {
		catID, tagID int64
		display      string
	}
	var targets []target
	seenCats := map[int64]bool{}
	for _, raw := range categories {
		cat := asMap(raw)
		if cat == nil {
			continue
		}
		name := strField(cat, "name")
		if name != "GSM_DATA" && name != "GSM_VOICE" && name != "GSM_SMS" {
			continue
		}
		catID, ok := parseLongID(cat["id"])
		if !ok || seenCats[catID] {
			continue
		}
		seenCats[catID] = true
		display := strField(cat, "displayName")
		if display == "" {
			display = name
		}
		tagID := catID
		for _, traw := range asList(cat["tags"]) {
			tag := asMap(traw)
			if tag != nil && strings.EqualFold(strField(tag, "name"), "all packs") {
				if parsed, ok := parseLongID(tag["id"]); ok {
					tagID = parsed
				}
				break
			}
		}
		targets = append(targets, target{catID, tagID, display})
	}

	rawBest, err := c.bestOffers()
	if err != nil {
		rawBest = nil // the app also treats Best Offers as optional
	}

	var merged []map[string]any
	seenIDs := map[string]bool{}
	codeToID := map[string]string{}
	for _, t := range targets {
		plans, err := c.categoryPlans(t.catID)
		if err != nil {
			return nil, err
		}
		for _, raw := range plans {
			pkg := asMap(raw)
			if pkg == nil {
				continue
			}
			// shallow copy so we don't mutate the decoded response
			cp := make(map[string]any, len(pkg)+2)
			for k, v := range pkg {
				cp[k] = v
			}
			idStr := strField(cp, "id")
			if idStr != "" {
				if seenIDs[idStr] {
					continue
				}
				seenIDs[idStr] = true
			}
			if sub := strField(asMap(cp["techInfo"]), "subscriptionCode"); sub != "" && idStr != "" {
				codeToID[sub] = idStr
			}
			cp["categoryId"] = t.tagID
			cp["categoryName"] = t.display
			merged = append(merged, cp)
		}
	}
	var normalizedBest []map[string]any
	for _, raw := range rawBest {
		if cm := asMap(raw); cm != nil {
			normalizedBest = append(normalizedBest, normalizeBestOffer(cm, codeToID))
		}
	}
	return &Catalog{BestOffers: normalizedBest, Packages: merged}, nil
}

// Matcher (exact port of PacksScreen.findFreeDailyDataPack, plus the two
// ChatGPT failure cases: structured validity object, conflicting MB amount).

func PackTitle(pkg map[string]any) string {
	if t := strField(asMap(pkg["displayInfo"]), "displayName"); t != "" {
		return t
	}
	if t := strField(pkg, "ncellName"); t != "" {
		return t
	}
	return "Ncell Pack"
}

var (
	htmlTagRe = regexp.MustCompile(`<[^>]*>`)
	spaceRe   = regexp.MustCompile(`\s+`)
	mbRe      = regexp.MustCompile(`(?i)(?:^|\D)(\d+(?:\.\d+)?)\s*MB\b`)
)

func packDesc(pkg map[string]any) string {
	text := htmlTagRe.ReplaceAllString(strField(asMap(pkg["displayInfo"]), "description"), " ")
	return strings.TrimSpace(spaceRe.ReplaceAllString(text, " "))
}

func SubscriptionCode(pkg map[string]any) string {
	if code := strField(asMap(pkg["techInfo"]), "subscriptionCode"); code != "" {
		return code
	}
	return strField(pkg, "subscriptionCode")
}

// explicitPrice returns (present, raw). Missing price must never read as Rs. 0.
func explicitPrice(pkg map[string]any) (bool, any) {
	if offering := asMap(pkg["productOfferingPrice"]); offering != nil {
		if v, ok := offering["price"]; ok {
			return true, v
		}
	}
	if list := asList(pkg["productOfferingPriceList"]); len(list) > 0 {
		if first := asMap(list[0]); first != nil {
			if v, ok := first["price"]; ok {
				return true, v
			}
		}
	}
	return false, nil
}

func validityOK(amount float64, unit string) bool {
	switch strings.ToUpper(unit) {
	case "DAY", "DAYS":
		return amount == 1
	case "HOUR", "HOURS", "HR", "HRS":
		return amount == 24
	}
	return false
}

func isExactlyOneDay(pkg map[string]any) bool {
	tech := asMap(pkg["techInfo"])
	if tech == nil {
		return false
	}
	// Structured validity object: {"duration":24,"unit":"hours"} or {"value":1,"unit":"days"}.
	if vm := asMap(tech["validity"]); vm != nil {
		amountStr := strField(vm, "duration")
		if amountStr == "" {
			amountStr = strField(vm, "value")
		}
		if amount, ok := toFloat(amountStr); ok {
			return validityOK(amount, strField(vm, "unit"))
		}
		return false
	}
	value := strField(tech, "validity")
	uom := strField(tech, "validityUom")
	if number, ok := toFloat(value); ok {
		return validityOK(number, uom)
	}
	m := regexp.MustCompile(`^(\d+(?:\.\d+)?)\s*([A-Za-z]+)$`).FindStringSubmatch(strings.TrimSpace(value))
	if m == nil {
		return false
	}
	amount, _ := strconv.ParseFloat(m[1], 64)
	return validityOK(amount, m[2])
}

func structuredDataMB(pkg map[string]any) (float64, bool) {
	for _, raw := range asList(pkg["accounts"]) {
		account := asMap(raw)
		if account == nil {
			continue
		}
		if !strings.Contains(strings.ToUpper(strField(account, "accountType")), "DATA") {
			continue
		}
		amount, ok := toFloat(strings.ReplaceAll(strField(account, "amount"), ",", ""))
		if !ok {
			continue
		}
		switch strings.ToUpper(strField(account, "amountUom")) {
		case "MB", "":
			return amount, true
		case "GB":
			return amount * 1024, true
		case "KB":
			return amount / 1024, true
		default:
			return 0, false
		}
	}
	return 0, false
}

// FreePackScore returns (score, matched).
func FreePackScore(pkg map[string]any) (int, bool) {
	present, priceRaw := explicitPrice(pkg)
	if !present || priceRaw == nil {
		return 0, false
	}
	price, ok := toFloat(priceRaw)
	if !ok || price != 0 {
		return 0, false
	}
	if SubscriptionCode(pkg) == "" || PackTitle(pkg) == "Ncell Pack" {
		return 0, false
	}
	if !isExactlyOneDay(pkg) {
		return 0, false
	}
	score := 0
	if dataMB, has := structuredDataMB(pkg); has {
		if dataMB != 100 {
			return 0, false
		}
		score += 4
	} else {
		// Text fallback: every explicit MB amount in title+description must
		// be exactly 100. A conflicting amount (e.g. title "Free 100MB
		// Daily", description "50MB") rejects the pack.
		text := PackTitle(pkg) + "\n" + packDesc(pkg)
		found := false
		for _, m := range mbRe.FindAllStringSubmatch(text, -1) {
			amount, err := strconv.ParseFloat(m[1], 64)
			if err != nil || amount != 100 {
				return 0, false
			}
			found = true
		}
		if !found {
			return 0, false
		}
		score += 2
	}
	category := strField(pkg, "categoryName")
	if strings.Contains(strings.ToUpper(category), "DATA") || strings.EqualFold(category, "best offer") {
		score++
	}
	if strings.EqualFold(category, "VOICE") || strings.EqualFold(category, "SMS") {
		return 0, false
	}
	title := strings.ToLower(PackTitle(pkg))
	if strings.Contains(title, "free") || strings.Contains(title, "daily") {
		score++
	}
	if toIntLike(pkg["dailyLimit"]) == 1 {
		score++
	}
	return score, true
}

// FindFreePack returns (pack, score, tied). A tie returns pack=nil, tied=true.
func FindFreePack(cat *Catalog) (map[string]any, int, bool) {
	type scored struct {
		pack  map[string]any
		score int
	}
	byCode := map[string]scored{}
	for _, entries := range [][]map[string]any{cat.Packages, cat.BestOffers} {
		for _, pkg := range entries {
			score, ok := FreePackScore(pkg)
			if !ok {
				continue
			}
			code := SubscriptionCode(pkg)
			if existing, seen := byCode[code]; !seen || score > existing.score {
				byCode[code] = scored{pkg, score}
			}
		}
	}
	ranked := make([]scored, 0, len(byCode))
	for _, s := range byCode {
		ranked = append(ranked, s)
	}
	sort.Slice(ranked, func(i, j int) bool { return ranked[i].score > ranked[j].score })
	if len(ranked) == 0 {
		return nil, 0, false
	}
	if len(ranked) > 1 && ranked[0].score == ranked[1].score {
		return nil, ranked[0].score, true
	}
	return ranked[0].pack, ranked[0].score, false
}

// Subscribe (port of AccountApi.subscribe).

func SubscribeBody(state *Account, pack map[string]any) (map[string]any, error) {
	code := SubscriptionCode(pack)
	var display map[string]any
	if list := asList(pack["displayInfo"]); len(list) > 0 {
		display = asMap(list[0])
	} else {
		display = asMap(pack["displayInfo"])
	}
	name := strField(pack, "ncellName")
	if name == "" {
		name = strField(pack, "productName")
	}
	if name == "" {
		name = strField(display, "displayName")
	}
	present, priceRaw := explicitPrice(pack)
	price := ""
	if present && priceRaw != nil {
		price = strings.TrimSpace(fmt.Sprint(priceRaw))
		if f, ok := priceRaw.(float64); ok && f == math.Trunc(f) {
			price = strconv.FormatInt(int64(f), 10)
		}
	}
	if code == "" || name == "" || price == "" {
		return nil, fmt.Errorf("matched pack is missing subscription code, name, or price; not claiming")
	}
	if p, ok := toFloat(price); !ok || p != 0 {
		return nil, fmt.Errorf("matched pack price is %q, not Rs. 0; not claiming", price)
	}
	return map[string]any{
		"productSubscriptionSummaryRequest": map[string]any{
			"deviceId":         state.DeviceID,
			"msisdn":           state.MSISDN,
			"subscriptionCode": code,
			"productName":      name,
			"productPrice":     price,
			"ncellProductName": name,
			"medium":           "APP",
			"linkId":           "0000000000000000",
			"termCode":         0,
			"useCoupon":        false,
			"deeplinkClickId":  "",
		},
		"requestHeader": requestHeader(state.MSISDN, "SUBSCRIBE", state.DeviceID),
	}, nil
}

func (c *Client) Subscribe(pack map[string]any) error {
	body, err := SubscribeBody(c.Account, pack)
	if err != nil {
		return err
	}
	// No auto-retry: an ambiguous failure may still have subscribed.
	status, payload, err := c.postRaw("/v1.0/billingmgt/product/subscribe", body, c.Account.AccessToken)
	if err != nil {
		return err
	}
	header := asMap(payload["responseHeader"])
	desc := strField(header, "responseDescDisplay")
	summary := asMap(payload["productSubscriptionSummaryResponse"])
	statusText := strField(summary, "status")
	if status >= 200 && status <= 299 && (desc == "BIL1000" || strings.EqualFold(statusText, "success")) {
		return nil
	}
	return buildAPIError(status, payload)
}

func DescribePack(pack map[string]any, score int) string {
	tech := asMap(pack["techInfo"])
	validity := strings.TrimSpace(strField(tech, "validity") + " " + strField(tech, "validityUom"))
	_, priceRaw := explicitPrice(pack)
	return fmt.Sprintf("%q code=%s price=%v validity=%q category=%q score=%d",
		PackTitle(pack), SubscriptionCode(pack), priceRaw, validity, strField(pack, "categoryName"), score)
}
