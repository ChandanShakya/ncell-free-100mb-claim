# Contributing

Claim-only scope: login OTP, check pack, claim, watch, multi-account,
history, notifications. No balance/pack-browsing/full-app features.

- Every implementation must pass `shared/matcher-fixtures.json`.
- Test offline with `shared/mock-server/`; never test with someone else's
  number, and never commit state/token files.
- Go: `cd go && go vet ./... && go test ./...`
- Rust: `cd rust && cargo test --workspace`
- Python: `python3 -m unittest discover -s python/tests`
- Keep dependencies minimal and justify new ones in the PR.
