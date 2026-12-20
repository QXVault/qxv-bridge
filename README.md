# qxv-bridge

Bridge for **QXV — Quantum X Vault**: wQXV lock/mint, burn/release, reserve audit, STARK validity proofs.

> Stage 0: axum HTTP service + in-memory store + validation + tests. Stage 2: PostgreSQL, relayer listening to source-chain events, STARK proofs via qxv-zkvm, on-chain wQXV calls.

## Status

🟡 **Stage 0 (Foundation).** Validated endpoints + in-memory store. Relayer, PostgreSQL, STARK verification — Stage 2+.

## Endpoints

| Method | Path | Purpose |
|--------|------|---------|
| GET | `/health` | Service health |
| POST | `/lock` | Lock asset on source chain (reserve += amount) |
| POST | `/mint` | Relayer mints wQXV (checks reserves >= minted + amount) |
| POST | `/burn` | User burns wQXV |
| POST | `/release` | Relayer releases asset (checks reserves >= amount) |
| GET | `/reserves` | All reserves + total_minted |
| GET | `/reserves/{asset}` | Reserve, minted, `reserves_match_supply` |

## Invariants

- **`reserves_match_supply`:** `reserves[asset] >= total_minted[asset]` — checked on mint and exposed in `/reserves/{asset}`.
- **No wrapped-wrapped:** `wQXV` cannot be locked, minted, burned, or released (only underlying assets).
- **Idempotency:** each `op_id = sha3_256(...)` can be processed once (`used_ops`).
- **Amounts:** positive u128 only.
- **User:** must start with `@`.
- **Proof:** non-empty string (STARK proof placeholder; real STARK verification — Stage 2).

## Lifecycle

1. **Lock:** user locks asset -> reserve += amount.
2. **Mint:** relayer mints wQXV (after STARK proof from source chain) -> total_minted += amount, user balance += amount.
3. **Burn:** user burns wQXV -> user balance -= amount, total_minted -= amount.
4. **Release:** relayer releases asset (after STARK proof from burn) -> reserve -= amount.

**Invariant:** `reserves >= total_minted` at all times.

## Assets

QXV, wQXV, QC20, BTC, ETH, USDT. `wQXV` is excluded from lock/mint/burn/release (it is the wrapped representation, not the underlying).

## Quick start

~~~bash
cargo build
BIND_ADDR=0.0.0.0:8087 cargo run
cargo test
~~~

## Tests

**16 tests passed:**

- `health_returns_ok`
- Lock: `lock_valid`, `lock_invalid_user`, `lock_unsupported_asset`, `lock_cannot_lock_wrapped`, `lock_empty_proof`, `duplicate_lock_rejected`
- Mint: `mint_insufficient_reserves`, `mint_cannot_mint_wrapped`
- Burn: `burn_insufficient_balance`, `burn_cannot_burn_wrapped`
- Release: `release_insufficient_liquidity`, `release_cannot_release_wrapped`
- Reserves: `reserves_empty`, `asset_reserve_unsupported`
- Lifecycle: `full_lifecycle_lock_mint_burn_release` — lock 1000 -> mint 500 -> burn 200 -> release 200 -> reserve 800, minted 300, `reserves_match_supply = true`

## Architecture

See [qxv-docs/docs/25-bridges.md](https://github.com/QXVault/qxv-docs/blob/main/docs/25-bridges.md).

**Stage 2+ roadmap:**

- **Relayer:** Rust service listening to source-chain `Locked` events -> generates STARK -> calls `mint`
- **STARK verification:** via `qxv-zkvm` (`zkvm-bridge` circuit)
- **PostgreSQL:** persist `reserves`, `total_minted`, `balances`, `used_ops`
- **On-chain wQXV:** integrate `qxv-contracts/wQXV.sol` (lock/mint/burn/release)
- **Reserve audit:** on-chain, anyone can verify `reserves >= total_minted`
- **Multisig relayers:** 3 of 5
- **Isolation:** bridge is the most attacked part; separate repo + separate audit

## Related

- [`qxv-docs/docs/25-bridges.md`](https://github.com/QXVault/qxv-docs/blob/main/docs/25-bridges.md)
- [`qxv-contracts/wQXV.sol`](https://github.com/QXVault/qxv-contracts/blob/main/src/wQXV.sol)
- [`qxv-dex`](https://github.com/QXVault/qxv-dex) — DEX (wQXV pairs)
- [`qxv-exchange`](https://github.com/QXVault/qxv-exchange) — CEX (wQXV)

## License

MIT (to be added at testnet stage).
