# Threat model

Status: Draft v0.1, testnet only. This is not an audit.

## Assets and actors

- **Assets:** tokens held by each fund, member claimable balances, the integrity of votes, and the factory registry.
- **Actors:** members, delegates, the organizer, the factory publisher, arbitrary callers, the frontend, the indexer and RPC providers.
- **Trust assumptions:** the Stellar network and the USDC SAC behave as specified, and members protect their own keys. The frontend, the indexer and the publisher are **not** trusted for fund safety.

## Threats and mitigations

| # | Threat | Mitigation | Test |
|---|---|---|---|
| T1 | An arbitrary caller withdraws funds. | No sweep or admin withdrawal; outgoing transfers only to stored recipients (I6). | Call every entrypoint from a random address. |
| T2 | A caller substitutes the recipient or amount during permissionless execution. | Parameters are read from storage; the function signatures take only IDs. | Fuzz `execute`, `payout` and `release_goal`. |
| T3 | Double payment or double claim. | Status checks and per-ID flags (I7). | Replays. |
| T4 | Vote manipulation: self-votes, duplicate votes, members added mid-vote. | Snapshot, exclusions and the once-per-address rule (I8). | Adversarial votes. |
| T5 | A threshold that can never be reached, freezing the fund. | Validated at creation (I9); deadlines release reservations. | Every `m` against every exclusion. |
| T6 | Reservation abuse: approving requests to lock liquidity. | Per-request cap, execution deadline and automatic release on expiry. | Many approvals followed by expiry. |
| T7 | Direct token transfers inflate spendable funds or members' credit. | Counted as `unallocated`; spending them needs governance (I5). | Direct transfer, then spend. |
| T8 | Malicious upgrade or WASM swap. | No upgrade entrypoint; pinned hash; append-only registry (I11). | Try to republish or overwrite. |
| T9 | Fake funds: an unregistered WASM deployed through the factory. | `create_fund` only deploys registered hashes; the registry is the source of truth. | Call with an unknown version or hash. |
| T10 | Wrong asset deposited. | Only the configured SAC (I12). | Deposit another SAC. |
| T11 | Archived storage locks the fund. | Permissionless `extend_ttl`; restore through simulation or `RestoreFootprintOp`. | TTL expiry tests in the test environment. |
| T12 | Budget exhaustion with unbounded loops. | `max_members ≤ 50`; pull-based withdrawals; per-round work only. | Benchmark the worst case against Soroban limits. |
| T13 | Arithmetic overflow or rounding theft. | `i128` checked math; round down; explicit remainder rule. | Property tests on splits. |
| T14 | The indexer or frontend shows a false balance. | The UI reads spendable from contract state; the indexer is informative only. | Reconciliation test, contract versus indexer. |
| T15 | A compromised publisher key. | It can only append new versions; existing funds are unaffected. Users choose a version at creation. | Act as the publisher against an existing fund. |
| T16 | A removed member loses funds they are owed. | Removal never touches `claimable` (I13). | Remove, then withdraw. |

## Out of scope

Key theft from a member's wallet, social coercion inside a group, off-chain agreements, the security of the Pollar or wallet providers, and mainnet operation.

## Tooling plan

Unit and negative tests with `soroban-sdk` testutils, property-based tests (`proptest`), fuzzing (`cargo fuzz` with the Soroban fuzz helpers), and the Scout static analyzer, with its findings and limitations documented in this folder.
