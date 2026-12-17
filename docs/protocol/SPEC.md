# Cuotita Collective Funds Protocol — Specification

Status: **Draft v0.1** (pre-implementation). Network: Stellar **testnet** only.
Companion documents: [INVARIANTS.md](INVARIANTS.md) · [COMPATIBILITY.md](COMPATIBILITY.md) · [THREAT_MODEL.md](THREAT_MODEL.md)

> The contracts described here are not implemented or audited yet. Nothing in this document is a claim about deployed code.

The key words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119.

---

## 1. Goals and non-goals

**Goals**
- Let any group create a collective fund on Soroban and pick its rules from a fixed set of audited-by-design rule modules, without writing code.
- Keep every unit of the fund accounted for on-chain, so any member can check the balance and its allocation without trusting the app or a database.
- Make every outgoing transfer follow an explicit rule. There is no administrator withdrawal.

**Non-goals**
- Mainnet deployment or real funds before an independent security review.
- Assets other than the configured USDC SAC.
- User-supplied code, plugins or upgradeable logic.
- Yield, lending or any off-chain custody.

## 2. Terminology

| Term | Meaning |
|---|---|
| Fund | One contract instance holding one asset and one configuration. |
| Core | The single versioned WASM that implements all rule modules. |
| Factory | Contract that deploys funds from registered WASM versions and keeps the registry. |
| Member | Address with status `Active` in a fund. |
| Organizer | Address that created the fund. It has no special rights over assets. |
| Delegate | Member allowed to vote on disbursement requests when the voting body is `Delegates`. |
| Base unit | Smallest unit of the asset (USDC on Stellar: 7 decimals, `i128`). |
| SAC balance | `token.balance(fund_address)` read from the Stellar Asset Contract. |
| Period | Contribution interval `[start + k·period_secs, start + (k+1)·period_secs)`. |

## 3. Architecture

```
            ┌───────────────────────────────┐
            │ Factory                       │
            │  versions: append-only         │──deploys──▶ Fund instance #1 (pinned to v1)
            │  registry: fund → (version,    │──deploys──▶ Fund instance #2 (pinned to v2)
            │            wasm_hash, config)  │
            └───────────────────────────────┘
                         ▲ publish_version (append only)
                   Publisher address
```

- One independent fund instance per group. Instances share no storage.
- No contract exposes an upgrade entrypoint (`update_current_contract_wasm` is never called) and no address holds upgrade authority.
- The **publisher** may only append `(version, wasm_hash)` records. It cannot delete or replace a record, change a fund's configuration, call protected fund operations or move assets.
- A new fund chooses a published version at creation. Existing funds stay pinned to their recorded WASM hash forever.

### 3.1 Factory interface

| Function | Auth | Effect |
|---|---|---|
| `publish_version(version: u32, wasm_hash: BytesN<32>)` | publisher | Appends a record. MUST fail if `version` exists or is not `latest + 1`. |
| `create_fund(creator, version, config: FundConfig, salt)` | creator | Validates `config` against the compatibility matrix, deploys the registered hash, calls `initialize`, records `(fund, version, wasm_hash, config_hash)`. MUST fail for an unregistered version. |
| `get_version(version)` / `latest_version()` | — | Read. |
| `get_fund(fund_address)` | — | Read registry entry. |

Funds are deployed with `deployer().with_current_contract(salt)`, so the address is derived from the factory and cannot be spoofed by deploying an arbitrary WASM elsewhere.

## 4. Fund configuration

`FundConfig` is fixed at initialization. **Economic fields are immutable after the first accepted deposit**; before that, they can only change by recreating the fund.

| Field | Type | Notes |
|---|---|---|
| `asset` | Address | MUST equal the factory's configured USDC SAC. |
| `admission` | `Open` \| `Approval` | With `Approval`, the organizer approves joins until delegates exist; then any delegate may approve. |
| `max_members` | u32 | 2 ≤ n ≤ 50. Bounds every loop-free design assumption. |
| `contribution` | `Open` \| `Fixed { amount, period_secs, grace_secs }` | |
| `voting_body` | `Delegates` \| `AllMembers` | Who votes on disbursement requests. |
| `modules` | set of `QuorumRequests`, `Rotation`, `Goal` | Exactly one *disbursement* module per fund in v1. See [COMPATIBILITY.md](COMPATIBILITY.md). |
| `quorum` | `{ m: u32 }` | Disbursement threshold. |
| `request` | `{ cap, vote_secs, exec_secs }` | Only with `QuorumRequests`. |
| `rotation` | `{ order: Vec<Address>, shortfall: Wait \| PayCollected \| Cancel }` | Only with `Rotation`. |
| `goal` | `{ target, deadline, beneficiary, excess: Reject \| CapAtTarget }` | Only with `Goal`. |

Claimable withdrawals and dissolution are lifecycle features present in every fund, not optional modules.

## 5. Accounting model

All amounts are `i128` base units. All arithmetic is checked; overflow aborts the transaction. Division rounds **down**, and the remainder is handled by an explicit rule (§8.3).

### 5.1 Categories (mutually exclusive)

| Category | Meaning |
|---|---|
| `fund_balance` | Accounted assets received through `deposit`, not yet allocated anywhere else. |
| `reserved` | Sum of amounts locked for approved, not-yet-executed disbursements. |
| `claimable` | Sum of per-member balances that members may withdraw (refunds, cancelled rounds, dissolution shares). |
| `liabilities` | Other outstanding obligations (e.g. a rotation payout due but not yet executed). |
| `unallocated` | Derived: `SAC balance − (fund_balance + reserved + claimable + liabilities)`, if positive. |

Records that are **not** assets: `contributed[member]` (historical, informational), `dues[member]` (owed but not received).

### 5.2 Formulas

```
accounted  = fund_balance + reserved + claimable + liabilities
unallocated = max(0, sac_balance − accounted)
spendable  = sac_balance − reserved − claimable − liabilities − unallocated   (= fund_balance when the invariant holds)
```

Every function that moves value MUST re-read `sac_balance` and MUST abort if `sac_balance < accounted` (see invariant I1).

### 5.3 Unallocated surplus

Tokens sent straight to the fund address with a SAC `transfer` are never credited to anyone. They can only leave `unallocated` through an `AllocateSurplus` governance proposal (§7), which moves the amount into `fund_balance` and emits an event. It cannot send tokens anywhere.

## 6. Membership

| Function | Auth | Rules |
|---|---|---|
| `join(member)` | member | `Open`: becomes `Active`. `Approval`: becomes `Pending`. Fails if `max_members` reached. |
| `approve_member(approver, member)` | approver | See `admission`. |
| `leave(member)` | member | Only if the member has no pending request and is not in an unfinished rotation slot. Financial rights (claimable) stay. |
| Removal | governance | `RemoveMember` proposal (§7). Removal never erases `claimable`, `dues` or `contributed`. |

The organizer can never be a delegate.

## 7. Governance

Two proposal families share one mechanism:

- **Disbursement requests** (module `QuorumRequests`), voted by `voting_body`.
- **Governance proposals**, always voted by all active members: `AddDelegate`, `RemoveDelegate`, `RemoveMember`, `AllocateSurplus`, `Dissolve`.

Rules for every proposal:
1. The eligible voter set is **snapshotted at creation** and never changes during that vote.
2. Exclusions are applied before the snapshot: the requester and the beneficiary of a disbursement; the target of `RemoveMember`.
3. The threshold is computed against the snapshot after exclusions. Creation MUST fail if the threshold exceeds the eligible count or the eligible count is 0.
4. One vote per eligible address (`Approve` or `Reject`). A second vote MUST fail.
5. A proposal is **approved** when approvals reach the threshold, and **rejected** when the remaining possible approvals can no longer reach it.

### 7.1 Fixed thresholds (decided before implementation)

With `E` = eligible voters after exclusions:

| Proposal | Threshold |
|---|---|
| Disbursement request | configured `m`, with `1 ≤ m ≤ E` |
| `AddDelegate`, `RemoveDelegate` | `⌊E/2⌋ + 1` (simple majority) |
| `RemoveMember` | `⌈2E/3⌉` |
| `AllocateSurplus` | `⌊E/2⌋ + 1` |
| `Dissolve` | `⌈2E/3⌉` |

Governance proposals expire after 7 days without approval.

## 8. Rule modules

### 8.1 Quorum requests

State machine:

```
Submitted ──approve≥m──▶ Approved ──execute──▶ Executed
    │                      │
    │ reject / vote_secs    │ exec_secs elapsed
    ▼                      ▼
 Rejected / Expired      Lapsed (reservation released)
```

- `submit_request(member, amount, recipient, memo_hash)`: active member; `0 < amount ≤ cap`; amount and recipient are immutable.
- On approval, `amount` moves `fund_balance → reserved`. If `fund_balance < amount`, the request stays `Submitted` (approved-pending-funds) until the vote deadline, then expires.
- `execute(request_id)`: **anyone**. Transfers `amount` to the stored recipient; `reserved −= amount`.
- `expire(request_id)`: **anyone**, after the relevant deadline; releases the reservation back to `fund_balance`.

### 8.2 Scheduled rotation

- Fixed `order` of members. Round `k` pays `order[k mod n]`.
- Each round collects up to `n × amount` from contributions received in that period.
- `finalize_period(k)`: **anyone**, after `period end + grace`. Records missed contributions as `dues`, then applies the shortfall policy:
  - `Wait`: the round stays open until fully funded.
  - `PayCollected`: the collected amount becomes a liability to the recipient.
  - `Cancel`: each payer's contribution for that round becomes `claimable` for that payer.
- `payout(k)`: **anyone**; pays the liability to the recipient stored for round `k`.
- A member who already received a payout still owes later contributions; missed ones stay in `dues`.
- Finalization touches only round `k` and is O(n) with `n ≤ max_members`. No unbounded loops.

### 8.3 Goal fund

- `target`, `deadline` and `beneficiary` are set at creation.
- `excess = Reject`: deposits that would exceed `target` fail. `CapAtTarget`: only the part up to `target` is accepted.
- `release_goal()`: **anyone**, if `fund_balance ≥ target` at or before `deadline` (reaching it exactly at the deadline counts). Pays the beneficiary.
- After the deadline without the target, `refund` makes each member's net contribution (received minus previous refunds or withdrawals) `claimable`. Rounding remainders go to the member with the largest contribution, ties broken by earliest join.

### 8.4 Claimable withdrawals

`withdraw(member)`: **member** auth; transfers the member's whole `claimable[member]` to the member address and zeroes it. Pull-based; never iterates over other members.

### 8.5 Dissolution

1. A `Dissolve` proposal is approved.
2. The fund enters `Dissolving`: no new deposits, requests or rounds.
3. Pending requests are expired, reservations released, and an active round is cancelled (contributions become claimable).
4. `fund_balance` is split pro-rata to each member's net contributions and moved to `claimable`. The remainder follows the rule in §8.3.
5. The fund becomes `Dissolved`. Claimable balances stay withdrawable forever (TTL maintenance permitting).

## 9. Permissionless execution

Anyone may call `execute`, `expire`, `finalize_period`, `payout`, `release_goal`, `refund` and `extend_ttl`. The caller can never choose a recipient, an amount or any protected parameter: they all come from storage.

## 10. Storage and TTL

| Data | Storage | Notes |
|---|---|---|
| Config, totals, counters, version | Instance | Extended on every write. |
| Members, requests, rounds, claimable | Persistent, keyed | Bounded by `max_members` and IDs. |
| Votes per proposal | Persistent | Removed or left to expire after resolution. |

`extend_ttl(keys)` is permissionless. Clients use the simulation's restore preamble when entries are archived, and fall back to a separate `RestoreFootprintOp` transaction if needed.

## 11. Events

Every state transition emits one event. Topics are `(symbol, fund-specific id)`, and data never contains personal information.

`fund_created`, `member_joined`, `member_approved`, `member_left`, `member_removed`, `deposit`, `surplus_detected`, `surplus_allocated`, `proposal_created`, `vote_cast`, `proposal_approved`, `proposal_rejected`, `request_executed`, `request_expired`, `period_finalized`, `round_paid`, `round_cancelled`, `goal_released`, `refund_opened`, `withdrawal`, `dissolution_started`, `dissolved`, `ttl_extended`.

## 12. Errors

Contract errors are a `#[contracterror]` enum with stable codes, grouped as follows: 1xx config, 2xx auth/membership, 3xx accounting, 4xx governance, 5xx module state, 6xx factory. The full list is fixed together with the implementation.

## 13. Off-chain components (informative)

- **Indexer:** keeps its own durable store with checkpoints and deduplication. RPC `getEvents` retention is about 7 days, so older history is backfilled from a ledger archive. The indexer is never the financial authority: balances shown as spendable are always read from contract state.
- **SDK:** TypeScript wrapper over the contract client, with a generic signer interface and Pollar as an optional adapter.
