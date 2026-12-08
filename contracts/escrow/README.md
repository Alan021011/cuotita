# Cuotita Soroban escrow v1 (experimental prototype, testnet only)

A first Soroban contract that holds a fund's tokens and releases a request only when a quorum of delegates approves it, or lets it expire without payout. It is **not** used by the live Cuotita MVP on mainnet, which keeps custody in the organizer's wallet.

## What it does
- `initialize(organizer, token, quorum, timeout_secs)`: sets the organizer, the token, the approval quorum and the request timeout.
- `balance`, `get_delegates`, `get_claim`: read-only queries.
- `add_delegate` / `remove_delegate`: organizer only.
- `submit_claim`: files a payout request.
- `vote`: delegates approve or reject; the payout is released automatically in the same transaction when the quorum is reached (with an insufficient-balance check).
- `expire_claim`: closes a request after its timeout without paying.

## Run the tests
Requires Rust and the `wasm32` target used by Soroban.

```bash
cargo test
```

Expected: `9 passed`. The suite covers approval, quorum not reached, duplicate vote, double payment, unauthorized vote, insufficient balance, rejection, expiry without payout and organizer-only permissions.

## Testnet deployments
| Contract ID | WASM hash | Notes |
|---|---|---|
| [`CB4PF3JCZRK65FTLECZF3UXQIRSLYE7SJFZIHZAOE25RP6S2QEXAVFWQ`](https://stellar.expert/explorer/testnet/contract/CB4PF3JCZRK65FTLECZF3UXQIRSLYE7SJFZIHZAOE25RP6S2QEXAVFWQ) | `f9bee80f380ae42db3abb9ac10f163515c9838d4fe1da6a442f7ffc9a8871d16` | First live test: deposit, claim, two delegate votes, automatic release on quorum (XLM used as a stand-in token) |
| [`CBDVUXLS4FG4JRYFXPI3LVGY2KKYX75KWTICZLG76SW5ADTWW7WNKM5W`](https://stellar.expert/explorer/testnet/contract/CBDVUXLS4FG4JRYFXPI3LVGY2KKYX75KWTICZLG76SW5ADTWW7WNKM5W) | `27709d80e2352fd22d58c5217c6a1de108fdace5445ace58c26226ba33bc1ec6` | End-to-end rehearsal from the app with real Pollar testnet accounts (XLM stand-in) |

The transaction history of each run is visible on the contract pages above.

## Known limitations (addressed by the proposed Collective Funds Protocol)
- Anyone can file a request; there is no on-chain membership.
- The organizer alone controls the delegate list.
- Requests live in instance storage, which does not scale.
- Approved requests are not reserved, so they can compete for the same funds.
- The app cannot verify that a fund is backed by this exact contract version.
- Tested on testnet only, with XLM as a stand-in token; no security review.
