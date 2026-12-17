# Invariants

Status: Draft v0.1. Each invariant MUST hold after every successful transaction, and each one maps to at least one property or fuzz test.

| ID | Invariant | Test idea |
|---|---|---|
| I1 | `sac_balance ≥ fund_balance + reserved + claimable + liabilities` | Random sequences of deposits, direct transfers, votes, executions and withdrawals; check after each step. |
| I2 | Every accounting category and every per-member value is `≥ 0`. | Same as I1. |
| I3 | `reserved = Σ amount` over requests in state `Approved`. | Recompute from storage after each step. |
| I4 | `claimable = Σ claimable[m]` over all members, current and former. | Recompute. |
| I5 | Spendable never counts `unallocated`, `dues` or `contributed`. | Direct SAC transfer, then try to spend it; it must fail. |
| I6 | Tokens leave the fund only through `execute`, `payout`, `release_goal` or `withdraw`, and only to a stored recipient. | Adversarial suite: every other entrypoint called by random addresses leaves `sac_balance` unchanged. |
| I7 | A request, round or goal is paid at most once. | Replay `execute`, `payout` and `release_goal` after success. |
| I8 | Each address votes at most once per proposal, and only if it is in the snapshot. | Duplicate votes, votes from the requester or beneficiary, votes from members who joined later. |
| I9 | The threshold never exceeds the eligible count of the snapshot. | Create proposals with every possible `m` and exclusion. |
| I10 | Economic config never changes after the first deposit. | Try every config path after a deposit. |
| I11 | A fund's WASM hash never changes, and the factory's version records are append-only. | Republish the same version, publish a gap, check old entries. |
| I12 | Only the configured asset changes accounting. | Deposit with another SAC; it must fail. |
| I13 | Removing or letting a member leave never reduces their `claimable`. | Remove a member with a claimable balance, then withdraw. |
| I14 | In `Dissolved`, `fund_balance = reserved = liabilities = 0`. | Dissolve from every module state. |
