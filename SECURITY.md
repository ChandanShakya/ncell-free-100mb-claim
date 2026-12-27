# Security

- These tools run locally. Your number, OTP, and tokens go only to Ncell's
  API (`sca.ncell.com.np`), never to the author or any other server.
- Tokens are stored in a local state file (mode 0600 where the OS supports
  it). Never share the state file, your OTP, or screenshots showing them.
- GUI versions bind `127.0.0.1` only and require a one-time token in the URL.
- The matcher only claims a pack with an explicit price of exactly Rs. 0,
  validity exactly 1 day / 24 hours, and exactly 100MB. A tie claims nothing.
  Subscribe is never auto-retried after an ambiguous failure.
- Ncell allows one session per number: logging in with these tools logs the
  phone app out, and vice versa.
- Report security issues via a GitHub issue without including tokens, OTPs,
  or your full number (mask it like `98******00`).
