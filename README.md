# Meridian ALM Core

Canonical contracts and deterministic risk primitives for the Meridian ALM system.

## Scope

This repository owns:

- the versioned `meridian.alm.v1` protobuf contract;
- bitemporal event and snapshot types;
- deterministic replay semantics;
- core cashflow, curve, IRRBB, LCR/NSFR, and accounting kernels; and
- stable Rust traits for strategy adapters.

It intentionally does not own Chronos storage or wire formats. Enterprise adapters consume Chronos sequences and translate them into ALM events defined here.

## Contract

The canonical schema is [`proto/meridian_alm.proto`](proto/meridian_alm.proto). Changes require a compatibility review and a new protobuf package or field number when they are not wire-compatible.

## Replay semantics

A snapshot is reproducible for a `(as_of_date, knowledge_time, sequence_range)` coordinate:

1. include events whose source sequence is in range;
2. include events known no later than `knowledge_time`;
3. apply events in source sequence order;
4. apply corrections by replacing the original event;
5. derive a deterministic snapshot digest from the coordinate and canonical state.

The current Rust model is a foundation for the complete engine. It validates identity, currency, amounts, curve ordering, and bitemporal bounds.

## Build and test

```bash
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

## Contributing

Install the repository hooks before making changes:

```bash
./scripts/install-hooks.sh
git switch -c feat/my-change
```

Direct commits and pushes to `main` are blocked locally and through the branch ruleset. Use Conventional Commit messages and sign commits with `git commit -s`.

## License

Apache License 2.0.
