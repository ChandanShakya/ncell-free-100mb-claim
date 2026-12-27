package claim

import (
	"bytes"
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
	"net/http"
	"os"
	"regexp"
	"strconv"
	"strings"
	"time"
)

const defaultBaseURL = "https://sca.ncell.com.np/adl/et/telco/selfcare/ncell/api"

// apiBaseURL allows offline mock testing via NCELL_CLAIM_BASE_URL.
func apiBaseURL() string {
	if v := os.Getenv("NCELL_CLAIM_BASE_URL"); v != "" {
		return v
	}
	return defaultBaseURL
}

const (
	appVersion = "8.4.0.0"
)

var (
	accessExpiredCodes = map[string]bool{"LGN2001": true, "LGN2002": true, "IMG5001": true}
	sessionDeadCodes   = map[string]bool{"LGN2004": true, "CAU2008": true}
)

type ExitError struct {
	msg  string
	code int
}

func (e *ExitError) Error() string { return e.msg }

func LoginNeeded(msg string) error  { return &ExitError{msg, 3} }
func PackNotFound(msg string) error { return &ExitError{msg, 2} }

type apiError struct {
	status int
	code   string
	desc   string
}

func (e *apiError) Error() string {
	msg := fmt.Sprintf("Ncell API error: HTTP %d, code %s", e.status, e.code)
	if e.desc != "" && e.desc != e.code {
		msg += " (" + e.desc + ")"
	}
	return msg
}

type Client struct {
	Account *Account
	save    func() error
	http    *http.Client
}

func NewClient(a *Account, save func() error) *Client {
	return &Client{Account: a, save: save, http: &http.Client{
		Timeout: 25 * time.Second,
		CheckRedirect: func(req *http.Request, via []*http.Request) error {
			return http.ErrUseLastResponse
		},
	}}
}

func newUUID() string {
	b := make([]byte, 16)
	_, _ = rand.Read(b)
	b[6] = (b[6] & 0x0f) | 0x40
	b[8] = (b[8] & 0x3f) | 0x80
	return fmt.Sprintf("%x-%x-%x-%x-%x", b[0:4], b[4:6], b[6:8], b[8:10], b[10:])
}

func newDeviceID() string {
	b := make([]byte, 8)
	_, _ = rand.Read(b)
	return hex.EncodeToString(b)
}

func requestHeader(msisdn, action, deviceID string) map[string]any {
	model := os.Getenv("NCELL_DEVICE_MODEL")
	if model == "" {
		model = "Android"
	}
	h := map[string]any{
		"requestId":     newUUID(),
		"timestamp":     time.Now().UTC().Format("2006-01-02T15:04:05.000Z"),
		"channel":       "sca",
		"deviceType":    "android",
		"deviceModel":   model,
		"networkType":   "WIFI",
		"clientip":      "N/A",
		"action":        action,
		"msisdn":        msisdn,
		"location":      "N/A",
		"primaryMsisdn": msisdn,
		"languageCode":  "1",
		"appVersion":    appVersion,
	}
	if deviceID != "" {
		h["deviceId"] = deviceID
	}
	return h
}

func (c *Client) postRaw(path string, body map[string]any, token string) (int, map[string]any, error) {
	raw, err := json.Marshal(body)
	if err != nil {
		return 0, nil, err
	}
	req, err := http.NewRequest(http.MethodPost, apiBaseURL()+path, bytes.NewReader(raw))
	if err != nil {
		return 0, nil, err
	}
	req.Header.Set("Accept", "application/json")
	req.Header.Set("Content-Type", "application/json; charset=utf-8")
	req.Header.Set("User-Agent", "ncell-free-100mb-claim/1.0")
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	resp, err := c.http.Do(req)
	if err != nil {
		if os.IsTimeout(err) {
			return 0, nil, errors.New("request timed out. Outcome unknown; check Active Packs before retrying")
		}
		return 0, nil, fmt.Errorf("could not reach Ncell servers: %w", err)
	}
	defer resp.Body.Close()
	text, err := io.ReadAll(resp.Body)
	if err != nil {
		return resp.StatusCode, nil, err
	}
	if len(bytes.TrimSpace(text)) == 0 {
		if resp.StatusCode >= 200 && resp.StatusCode <= 299 {
			return resp.StatusCode, map[string]any{}, nil
		}
		return resp.StatusCode, nil, &apiError{resp.StatusCode, fmt.Sprintf("HTTP%d", resp.StatusCode), ""}
	}
	var parsed any
	if err := json.Unmarshal(text, &parsed); err != nil {
		return resp.StatusCode, nil, &apiError{resp.StatusCode, fmt.Sprintf("HTTP%d", resp.StatusCode), ""}
	}
	switch v := parsed.(type) {
	case map[string]any:
		return resp.StatusCode, v, nil
	case []any:
		return resp.StatusCode, map[string]any{"items": v}, nil
	default:
		return resp.StatusCode, nil, &apiError{resp.StatusCode, fmt.Sprintf("HTTP%d", resp.StatusCode), ""}
	}
}

func buildAPIError(status int, payload map[string]any) error {
	header, _ := payload["responseHeader"].(map[string]any)
	desc := strings.TrimSpace(strField(header, "responseDescDisplay"))
	rawCode := ""
	if v, ok := header["responseCode"]; ok && v != nil {
		rawCode = strings.TrimSpace(fmt.Sprint(v))
	}
	code := ""
	if regexp.MustCompile(`^[A-Z]{2,8}\d{4}$`).MatchString(desc) {
		code = desc
	} else if rawCode != "" && len(rawCode) <= 32 && regexp.MustCompile(`^[A-Za-z0-9]+$`).MatchString(rawCode) {
		code = rawCode
	} else {
		code = fmt.Sprintf("HTTP%d", status)
	}
	return &apiError{status, code, desc}
}

func (c *Client) postChecked(path string, body map[string]any, token string) (map[string]any, error) {
	status, payload, err := c.postRaw(path, body, token)
	if err != nil {
		return nil, err
	}
	header, _ := payload["responseHeader"].(map[string]any)
	var code *string
	if v, ok := header["responseCode"]; ok && v != nil {
		s := fmt.Sprint(v)
		// JSON numbers decode as float64; "200" arrives as 200 -> "200" via %v? float prints 200.
		if f, isFloat := v.(float64); isFloat && f == math.Trunc(f) {
			s = strconv.FormatInt(int64(f), 10)
		}
		code = &s
	}
	ok := code != nil && *code == "200"
	if status < 200 || status > 299 || !ok {
		return nil, buildAPIError(status, payload)
	}
	return payload, nil
}

func parseExpiryMs(raw any) int64 {
	if raw == nil {
		return 0
	}
	if n, ok := toFloat(raw); ok && n > 0 {
		return time.Now().UnixMilli() + int64(n*1000)
	}
	text := strings.TrimSpace(fmt.Sprint(raw))
	for _, layout := range []string{"2006-01-02T15:04:05.000Z", "2006-01-02T15:04:05Z", "2006-01-02 15:04:05"} {
		if t, err := time.ParseInLocation(layout, text, time.UTC); err == nil {
			return t.UnixMilli()
		}
	}
	return 0
}

func (c *Client) applyTokens(payload map[string]any) error {
	var body map[string]any
	for _, key := range []string{"validateOTPResponse", "refreshTokenResponse", "userAuthResponse"} {
		if v, ok := payload[key].(map[string]any); ok {
			body = v
			break
		}
	}
	if body == nil {
		return errors.New("login response had no token block; not saving anything")
	}
	access := strings.TrimSpace(strField(body, "accessToken"))
	if access == "" {
		return errors.New("login response had no access token; not saving anything")
	}
	c.Account.AccessToken = access
	if refresh := strings.TrimSpace(strField(body, "refreshToken")); refresh != "" {
		c.Account.RefreshToken = refresh
	}
	c.Account.ExpiresAtMs = parseExpiryMs(body["expiresIn"])
	return c.save()
}

// StartLogin sends the OTP. Caller must have shown the one-session warning.
func (c *Client) StartLogin(number string) error {
	msisdn, err := NormalizeMSISDN(number)
	if err != nil {
		return err
	}
	if c.Account.MSISDN != msisdn || c.Account.DeviceID == "" {
		c.Account.DeviceID = newDeviceID()
		c.Account.ClearAuth()
	}
	c.Account.MSISDN = msisdn
	body := map[string]any{
		"generateOTPRequest": map[string]any{"msisdn": msisdn, "deviceId": c.Account.DeviceID, "action": "LOGIN"},
		"requestHeader":      requestHeader(msisdn, "LOGIN", c.Account.DeviceID),
	}
	_, err = c.postChecked("/v1.0/user/otp/generate", body, "")
	return err
}

func (c *Client) VerifyOTP(otp string) error {
	otp = strings.TrimSpace(otp)
	if len(otp) < 4 || len(otp) > 8 {
		return errors.New("enter a valid 6-digit OTP")
	}
	for _, ch := range otp {
		if ch < '0' || ch > '9' {
			return errors.New("enter a valid 6-digit OTP")
		}
	}
	body := map[string]any{
		"validateOTPRequest": map[string]any{
			"msisdn":    c.Account.MSISDN,
			"deviceId":  c.Account.DeviceID,
			"otpDetail": map[string]any{"action": "LOGIN", "otp": otp},
		},
		"requestHeader": requestHeader(c.Account.MSISDN, "LOGIN", c.Account.DeviceID),
	}
	payload, err := c.postChecked("/v1.0/user/otp/validate", body, "")
	if err != nil {
		return err
	}
	c.Account.LastClaimDate = ""
	c.Account.LastClaimCode = ""
	return c.applyTokens(payload)
}

func (c *Client) refresh() error {
	if c.Account.RefreshToken == "" {
		return LoginNeeded("session expired and no refresh token saved. Log in again")
	}
	body := map[string]any{
		"refreshTokenRequest": map[string]any{"refreshToken": c.Account.RefreshToken},
		// The app really sends LOGOUT_ACTION here; keep parity with the fork.
		"requestHeader": requestHeader(c.Account.MSISDN, "LOGOUT_ACTION", c.Account.DeviceID),
	}
	payload, err := c.postChecked("/v1.0/user/refresh/token", body, "")
	if err != nil {
		var ae *apiError
		if errors.As(err, &ae) && (sessionDeadCodes[ae.code] || (ae.status == 401 && accessExpiredCodes[ae.code])) {
			return LoginNeeded("session is dead. Log in again with a fresh OTP")
		}
		return err
	}
	return c.applyTokens(payload)
}

func (c *Client) Authenticated(fn func() (any, error)) (any, error) {
	if c.Account.IsExpired() {
		if err := c.refresh(); err != nil {
			return nil, err
		}
	}
	result, err := fn()
	if err == nil {
		return result, nil
	}
	var ae *apiError
	if !errors.As(err, &ae) {
		return nil, err
	}
	if sessionDeadCodes[ae.code] {
		return nil, LoginNeeded("session is dead. Log in again with a fresh OTP")
	}
	if !(ae.status == 401 && (accessExpiredCodes[ae.code] || ae.code == "HTTP401")) {
		return nil, err
	}
	if err := c.refresh(); err != nil {
		return nil, err
	}
	result, err = fn()
	if err != nil {
		var ae2 *apiError
		if errors.As(err, &ae2) && sessionDeadCodes[ae2.code] {
			return nil, LoginNeeded("session is dead. Log in again with a fresh OTP")
		}
	}
	return result, err
}
