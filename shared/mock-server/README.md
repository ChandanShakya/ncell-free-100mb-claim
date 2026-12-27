# Mock Ncell API

Offline mock of the Ncell self-care endpoints the claim tools use.
Python 3 stdlib only, no real account touched.

```bash
python3 mock_ncell.py --port 8799 --scenario pack       # free pack present, claim succeeds
python3 mock_ncell.py --port 8799 --scenario nopack     # pack absent
python3 mock_ncell.py --port 8799 --scenario tie        # two packs tie, claim nothing
python3 mock_ncell.py --port 8799 --scenario claim-fail # subscribe fails
```

OTP is always `123456`. Tools that support a base-URL override
(`NCELL_CLAIM_BASE_URL=http://127.0.0.1:8799`) can run end-to-end
against it: login → catalog → check → claim.
