# Module compatibility matrix

Status: Draft v0.1. `create_fund` MUST reject any configuration that is not marked ✅.

v1 allows **exactly one disbursement module per fund**. Claimable withdrawals and dissolution exist in every fund.

| Disbursement module | Contribution `Open` | Contribution `Fixed` | Voting body `Delegates` | Voting body `AllMembers` | Admission `Open` | Admission `Approval` |
|---|---|---|---|---|---|---|
| Quorum requests | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Scheduled rotation | ❌ (needs a fixed amount) | ✅ | n/a (no votes on payouts) | n/a | ❌ (order is fixed at creation) | ✅ (all members approved before the first round) |
| Goal fund | ✅ | ✅ | n/a | n/a | ✅ | ✅ |

Cross-field rules:

| Rule | Reason |
|---|---|
| `Rotation.order` contains every member exactly once, and `len = max_members`. | Every member is paid once per cycle. |
| `Goal.beneficiary` cannot change. | It is declared at creation. |
| `QuorumRequests.cap ≤ 2^63` and `exec_secs ≥ 1 hour`. | Overflow margin and a realistic execution window. |
| `1 ≤ quorum.m ≤ max_members − 2` for requests. | The requester and the beneficiary are excluded, so at least `m` voters must remain. |
| Two or more disbursement modules | ❌ in v1. Combining them would need per-module budgets; this is planned for a later version. |
