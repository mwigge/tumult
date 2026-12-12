## Tumult gate: payments-api

**WARN**: score 100.0, band excellent, 3 run(s)

- re-test asked for cif-0001 after payments-api 1.5.0 in prod on 2026-12-04, due by 2027-01-03 (Art. 11(6)(a), substantive changes)

Latest evidence: `run-7` at 2026-12-04T16:17:13Z.

### Functions

| Function | Tier |
|---|---|
| cif-0001 | critical |
| cif-0002 | important |

### Re-test after a change

Setting `warn`: an open re-test makes the verdict at least `warn`. State: asked.

| Function | Row | Environment | Changes | State | Due |
|---|---|---|---|---|---|
| cif-0001 | Art. 11(6)(a), substantive changes | prod | payments-api 1.4.2 to 1.5.0, ledger\|v2 7 | asked | 2027-01-03 |
| cif-0002 | Art. 11(6)(a), substantive changes | staging | payments-api 1.4.2 to 1.5.0 | overdue, accepted until 2026-12-11 | 2026-11-24 |

Version 1.6.0 after 1.5.0 in prod: substantive, asks for a re-test (dora.art11.6.a.change).

### DORA rows

operating 1, none 1, no events 1.

Below their expected status:

| Row | Function | Status | Expected |
|---|---|---|---|
| Art. 11(6)(a) | cif-0001 | insufficient | operating |
