# Contributing to Cuotita

Thanks for your interest in Cuotita. Contributions, issues and feedback are welcome.

## Repository layout

- `main` — the Next.js app (live MVP: mutual-aid funds for delivery riders) and the public landing page.
- `feat/escrow-soroban` — the Soroban escrow v1 prototype (testnet only), under `contracts/escrow/`.

## Development

App:

```bash
npm ci
npm run dev
npm test
```

Soroban contract (on `feat/escrow-soroban`):

```bash
cd contracts/escrow
cargo test
```

## Pull requests

1. Open an issue first for larger changes, so the scope can be agreed.
2. Keep pull requests focused; include tests for contract or accounting changes.
3. Make sure `npm test` (app) or `cargo test` (contracts) passes.
4. Never commit secrets, private keys or `.env` files.

## Security

Do not open public issues for vulnerabilities. Contact the maintainers privately through GitHub.
The contracts in this repository are testnet prototypes and have not been audited; do not use them with real funds.

## License

By contributing, you agree that your contributions are licensed under the Apache License, Version 2.0 (see `LICENSE`).
