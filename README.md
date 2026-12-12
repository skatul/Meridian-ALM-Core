# Meridian ALM Core

Canonical contracts and deterministic risk primitives for the Meridian ALM system.

## Scope

This repository owns:

- the versioned `meridian.alm.v1` protobuf contract;
- benchmark curve identifiers for SOFR, Term SOFR, €STR/Euribor, SONIA, TONA, CORRA, SARON, and AONIA;
- curve interpolation and repo rollover cashflow primitives;
- bitemporal event and snapshot types;
- deterministic replay semantics;
- core cashflow, curve, IRRBB, LCR/NSFR, and accounting kernels; and
- stable Rust traits for strategy adapters.

It intentionally does not own Chronos storage or wire formats. Enterprise adapters consume Chronos sequences and translate them into ALM events defined here.

## Contract

The canonical schema is [`proto/meridian_alm.proto`](proto/meridian_alm.proto). Changes require a compatibility review and a new protobuf package or field number when they are not wire-compatible.

Benchmark observations must retain their currency, index, curve kind, as-of date, source, and fixing knowledge time. Term SOFR is distinct from overnight SOFR and must use its matching forward curve/fixing; never infer or relabel one as the other. The Rust benchmark curve API currently provides validated linear interpolation, not curve bootstrapping or a production discounting model.

Repo terms distinguish fixed maturity from automatic rollover frequency (overnight, weekly, month-end, or custom tenor). `BusinessCalendar` records have a region, source, weekend definition, explicit holiday dates, and a validity window. Repo terms select the exact calendar and business-day convention; the date-aware Rust projector rejects mismatched calendars and dates outside coverage. The legacy year-based projector cannot apply a calendar and rejects calendar-bound terms. No regional holidays are bundled or inferred. Booked versus shadow status belongs to the position/event and shadow trades must be excluded from official totals unless explicitly requested.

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
