# Cuotita fund contract (testnet prototype)

The core of the [Cuotita Collective Funds Protocol](../../docs/protocol/SPEC.md): accounting, membership, contributions, governance, claimable withdrawals, dissolution and the quorum-requests disbursement module.

> Testnet only. Not audited. Do not use with real funds.

## Status

| Part | SPEC | Status |
|---|---|---|
| Accounting (exclusive categories, unallocated surplus) | §5 | Implemented |
| Membership (open / approval, max 50) | §6 | Implemented |
| Contributions (open / fixed per period, dues) | §4, §8.2 | Implemented |
| Governance (snapshot voting, delegates, removal, surplus, dissolve) | §7 | Implemented |
| Claimable withdrawals and dissolution | §8.4, §8.5 | Implemented |
| Quorum requests module | §8.1 | Implemented |
| Rotation and goal modules | §8.2, §8.3 | Not yet |
| Factory and version registry | §3 | Not yet |

## Build and test

```bash
cargo test                                         # 35 tests
cargo build --target wasm32v1-none --release       # ~72.5 KB WASM
```

## Testnet deployment (v0.1)

- Contract: [`CDFS6ZUIUD4HC53IJPVG5VSMKVEVTJW6VQVLUOAVOBKO2VZW3FY3LLV3`](https://stellar.expert/explorer/testnet/contract/CDFS6ZUIUD4HC53IJPVG5VSMKVEVTJW6VQVLUOAVOBKO2VZW3FY3LLV3)
- WASM SHA-256: `dd690de5384af5c398e2a3025882d57afa8f631fc16b35438ee4eb4eaa249cf6`
- Asset: Circle testnet USDC. Issuer `GBBD47IF6LWK7P7MDEVSCWR7DPUWV3NY3DTQEVFL4NAT4AQH3ZLLFLA5`, SAC `CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA`
- Config: open admission, open contributions, all members vote, `m = 2`, cap 50 USDC, 1-day voting and execution windows.

Demonstrated lifecycle (throwaway test accounts):

| Step | Result | Transaction |
|---|---|---|
| Initialize | `fund_created` | [e2eb07…0b71](https://stellar.expert/explorer/testnet/tx/e2eb073f5af20d861debc445071577842f33e904b218836ac8df78280f420b71) |
| 4 members join | `Active` | e.g. [d5fd60…bc8e](https://stellar.expert/explorer/testnet/tx/d5fd6008bbb9d73d693c627aa8fbcf58b60fc750668f1f01bec51b9df8b9bc8e) |
| Deposits 60 + 40 USDC | fund_balance = 100 USDC | — |
| Carol requests 30 USDC for herself | request 0 | [495343…eb66](https://stellar.expert/explorer/testnet/tx/4953439ad97181db86a439999d0f69d372e6e7124625face39e79a8db1b8eb66) |
| Carol votes on her own request | rejected in simulation (`#402 NotEligible`) | — |
| Alice approves | `Submitted` | [856722…e825](https://stellar.expert/explorer/testnet/tx/856722fc06d4f6b6e8f4be1bc0b2a1d2af6645e285e4242ddb87f763a350e825) |
| Bob approves | `Approved`, 30 USDC reserved | [e45036…b582](https://stellar.expert/explorer/testnet/tx/e4503663e3eda74e3c4849d572e76080f212cab7c96f0cf14ca1d0c1ef1ab582) |
| Dave (anyone) executes | 30 USDC paid to Carol | [8ddbbf…0850](https://stellar.expert/explorer/testnet/tx/8ddbbff472261089c7ec7023037497add68a17cec658ac5a36796a44970a0850) |
| Execute again | rejected (`#504 RequestClosed`) | — |
| Dave sends 5 USDC directly to the contract | `unallocated = 5 USDC`, spendable unchanged at 70 USDC | [3eacb8…2fbd](https://stellar.expert/explorer/testnet/tx/3eacb8e674239d36faf9d41f75064985e961eca91c0aedfd6b804b5238592fbd) |

This instance was deployed directly, not through a factory, because the factory is not built yet.
