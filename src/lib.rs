// SPDX-License-Identifier: Apache-2.0
//! Deterministic bitemporal state reconstruction for Meridian ALM.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BitemporalCoordinate {
    pub as_of_date: String,
    pub knowledge_time_unix_ns: i64,
    pub source_sequence_start: u64,
    pub source_sequence_end: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BookPosition {
    pub id: String,
    pub name: String,
    pub book: AccountingBook,
    pub side: PositionSide,
    pub tradable_type: TradableType,
    pub currency: String,
    pub notional: f64,
    pub book_value: f64,
    pub coupon_rate: f64,
    pub spread_bps: f64,
    pub maturity_years: f64,
    pub repricing_years: f64,
    pub hqla_tier: HqlaTier,
    pub encumbered: bool,
    pub source_sequence: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiquidityVenue {
    pub id: String,
    pub name: String,
    pub venue_type: VenueType,
    pub currency: String,
    pub available_cash: f64,
    pub posted_initial_margin: f64,
    pub variation_margin_call: f64,
    pub pledged_collateral: f64,
    pub unencumbered_hqla: f64,
    pub haircut_pct: f64,
    pub intraday_buffer_min: f64,
    pub sweep_priority: i32,
    pub source_sequence: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct YieldCurvePoint {
    pub tenor: String,
    pub years: f64,
    pub rate_pct: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct YieldCurve {
    pub points: Vec<YieldCurvePoint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountingBook {
    Htm,
    Afs,
    Fvtpl,
    Hedge,
    Banking,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PositionSide {
    Asset,
    Liability,
    Derivative,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TradableType {
    FixedLoan,
    FloatingLoan,
    TreasuryBond,
    MortgageMbs,
    Nmd,
    TermCd,
    Repo,
    ReverseRepo,
    IrSwap,
    CrossCurrencySwap,
    ExoticCapFloor,
    StructuredNote,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HqlaTier {
    Level1,
    Level2A,
    Level2B,
    NonHqla,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VenueType {
    CentralBank,
    NostroBank,
    ExchangeCcp,
    PrimeBroker,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AlmEvent {
    PositionUpsert(BookPosition),
    PositionDelete {
        position_id: String,
    },
    VenueUpsert(LiquidityVenue),
    CurveUpsert {
        currency: String,
        curve: YieldCurve,
    },
    Correction {
        replaces_event_id: String,
        replacement: Box<EventEnvelope>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventEnvelope {
    pub event_id: String,
    pub effective_time_unix_ns: i64,
    pub knowledge_time_unix_ns: i64,
    pub source_sequence: u64,
    pub source_system: String,
    pub payload: AlmEvent,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AlmSnapshot {
    pub positions: BTreeMap<String, BookPosition>,
    pub venues: BTreeMap<String, LiquidityVenue>,
    pub curves: BTreeMap<String, YieldCurve>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayError {
    pub event_id: String,
    pub reason: String,
}

impl fmt::Display for ReplayError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.event_id, self.reason)
    }
}

impl std::error::Error for ReplayError {}

pub trait SnapshotDigest {
    fn digest(&self, coordinate: &BitemporalCoordinate, snapshot: &AlmSnapshot) -> String;
}

pub struct DeterministicSnapshotDigest;

impl SnapshotDigest for DeterministicSnapshotDigest {
    fn digest(&self, coordinate: &BitemporalCoordinate, snapshot: &AlmSnapshot) -> String {
        let mut encoded = format!(
            "{}|{}|{}|{}",
            coordinate.as_of_date,
            coordinate.knowledge_time_unix_ns,
            coordinate.source_sequence_start,
            coordinate.source_sequence_end
        );
        encoded.push_str("|snapshot-v1");
        for (id, position) in &snapshot.positions {
            encoded.push_str(&format!(
                "|position:{id}:{:?}:{:?}:{:?}:{:.12}:{:.12}:{:.12}:{}",
                position.book,
                position.side,
                position.tradable_type,
                position.notional,
                position.book_value,
                position.coupon_rate,
                position.source_sequence
            ));
        }
        for (id, venue) in &snapshot.venues {
            encoded.push_str(&format!(
                "|venue:{id}:{:?}:{:.12}:{:.12}:{:.12}:{}",
                venue.venue_type,
                venue.available_cash,
                venue.posted_initial_margin,
                venue.variation_margin_call,
                venue.source_sequence
            ));
        }
        for (currency, curve) in &snapshot.curves {
            encoded.push_str(&format!("|curve:{currency}:{}", curve.points.len()));
            for point in &curve.points {
                encoded.push_str(&format!(
                    ":{}:{:.12}:{:.12}",
                    point.tenor, point.years, point.rate_pct
                ));
            }
        }
        format!("{:016x}", fnv1a_64(encoded.as_bytes()))
    }
}

pub fn replay(
    events: &[EventEnvelope],
    coordinate: &BitemporalCoordinate,
) -> Result<AlmSnapshot, ReplayError> {
    let mut snapshot = AlmSnapshot::default();
    let corrected_events = events
        .iter()
        .filter(|event| {
            event.source_sequence >= coordinate.source_sequence_start
                && event.source_sequence <= coordinate.source_sequence_end
                && event.effective_time_unix_ns <= coordinate.knowledge_time_unix_ns
                && event.knowledge_time_unix_ns <= coordinate.knowledge_time_unix_ns
        })
        .filter_map(|event| {
            if let AlmEvent::Correction {
                replaces_event_id, ..
            } = &event.payload
            {
                Some(replaces_event_id.clone())
            } else {
                None
            }
        })
        .collect::<BTreeSet<_>>();

    for event in events {
        if event.source_sequence < coordinate.source_sequence_start
            || event.source_sequence > coordinate.source_sequence_end
            || event.effective_time_unix_ns > coordinate.knowledge_time_unix_ns
            || event.knowledge_time_unix_ns > coordinate.knowledge_time_unix_ns
        {
            continue;
        }

        if corrected_events.contains(&event.event_id) {
            continue;
        }

        if let AlmEvent::Correction { replacement, .. } = &event.payload {
            apply_event(&mut snapshot, replacement)?;
        } else {
            apply_event(&mut snapshot, event)?;
        }
    }

    Ok(snapshot)
}

fn apply_event(snapshot: &mut AlmSnapshot, event: &EventEnvelope) -> Result<(), ReplayError> {
    match &event.payload {
        AlmEvent::PositionUpsert(position) => {
            validate_position(position)?;
            snapshot
                .positions
                .insert(position.id.clone(), position.clone());
        }
        AlmEvent::PositionDelete { position_id } => {
            snapshot.positions.remove(position_id);
        }
        AlmEvent::VenueUpsert(venue) => {
            validate_venue(venue)?;
            snapshot.venues.insert(venue.id.clone(), venue.clone());
        }
        AlmEvent::CurveUpsert { currency, curve } => {
            validate_curve(curve)?;
            snapshot.curves.insert(currency.clone(), curve.clone());
        }
        AlmEvent::Correction { .. } => {
            return Err(ReplayError {
                event_id: event.event_id.clone(),
                reason: "nested corrections are not supported".to_owned(),
            });
        }
    }
    Ok(())
}

fn validate_position(position: &BookPosition) -> Result<(), ReplayError> {
    if position.id.trim().is_empty()
        || position.currency.len() != 3
        || position.notional < 0.0
        || !position.notional.is_finite()
        || position.maturity_years < 0.0
        || position.repricing_years < 0.0
    {
        return Err(ReplayError {
            event_id: position.id.clone(),
            reason: "invalid position".to_owned(),
        });
    }
    Ok(())
}

fn validate_venue(venue: &LiquidityVenue) -> Result<(), ReplayError> {
    if venue.id.trim().is_empty()
        || venue.currency.len() != 3
        || venue.available_cash < 0.0
        || venue.posted_initial_margin < 0.0
        || venue.variation_margin_call < 0.0
        || venue.pledged_collateral < 0.0
        || venue.unencumbered_hqla < 0.0
        || !(0.0..=100.0).contains(&venue.haircut_pct)
    {
        return Err(ReplayError {
            event_id: venue.id.clone(),
            reason: "invalid liquidity venue".to_owned(),
        });
    }
    Ok(())
}

fn validate_curve(curve: &YieldCurve) -> Result<(), ReplayError> {
    if curve.points.is_empty()
        || curve.points.windows(2).any(|pair| {
            pair[0].years >= pair[1].years
                || !pair[0].years.is_finite()
                || !pair[1].years.is_finite()
                || !pair[0].rate_pct.is_finite()
                || !pair[1].rate_pct.is_finite()
        })
    {
        return Err(ReplayError {
            event_id: "curve".to_owned(),
            reason: "curve points must be finite and sorted by tenor".to_owned(),
        });
    }
    Ok(())
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coordinate(end: u64) -> BitemporalCoordinate {
        BitemporalCoordinate {
            as_of_date: "2026-12-11".to_owned(),
            knowledge_time_unix_ns: 1_000,
            source_sequence_start: 1,
            source_sequence_end: end,
        }
    }

    fn position(id: &str, sequence: u64, notional: f64) -> EventEnvelope {
        EventEnvelope {
            event_id: format!("event-{sequence}"),
            effective_time_unix_ns: 500,
            knowledge_time_unix_ns: 700,
            source_sequence: sequence,
            source_system: "core-banking".to_owned(),
            payload: AlmEvent::PositionUpsert(BookPosition {
                id: id.to_owned(),
                name: "Test position".to_owned(),
                book: AccountingBook::Htm,
                side: PositionSide::Asset,
                tradable_type: TradableType::TreasuryBond,
                currency: "USD".to_owned(),
                notional,
                book_value: notional,
                coupon_rate: 4.0,
                spread_bps: 0.0,
                maturity_years: 5.0,
                repricing_years: 5.0,
                hqla_tier: HqlaTier::Level1,
                encumbered: false,
                source_sequence: sequence,
            }),
        }
    }

    #[test]
    fn replay_is_deterministic_and_sequence_bounded() {
        let events = [position("p1", 1, 100.0), position("p1", 2, 120.0)];
        let first = replay(&events, &coordinate(2)).unwrap();
        let second = replay(&events, &coordinate(2)).unwrap();

        assert_eq!(first, second);
        assert_eq!(first.positions["p1"].notional, 120.0);
        assert!(replay(&events, &coordinate(1)).unwrap().positions["p1"].notional == 100.0);
    }

    #[test]
    fn knowledge_time_excludes_late_events() {
        let mut event = position("p1", 1, 100.0);
        event.knowledge_time_unix_ns = 2_000;
        let snapshot = replay(&[event], &coordinate(1)).unwrap();

        assert!(snapshot.positions.is_empty());
    }

    #[test]
    fn future_correction_does_not_replace_known_state() {
        let original = position("p1", 1, 100.0);
        let replacement = position("p1", 2, 150.0);
        let correction = EventEnvelope {
            event_id: "correction-1".to_owned(),
            effective_time_unix_ns: 500,
            knowledge_time_unix_ns: 2_000,
            source_sequence: 3,
            source_system: "enterprise".to_owned(),
            payload: AlmEvent::Correction {
                replaces_event_id: original.event_id.clone(),
                replacement: Box::new(replacement),
            },
        };

        let snapshot = replay(&[original, correction], &coordinate(3)).unwrap();
        assert_eq!(snapshot.positions["p1"].notional, 100.0);
    }

    #[test]
    fn correction_replaces_the_original_event() {
        let original = position("p1", 1, 100.0);
        let replacement = position("p1", 2, 150.0);
        let correction = EventEnvelope {
            event_id: "correction-1".to_owned(),
            effective_time_unix_ns: 500,
            knowledge_time_unix_ns: 800,
            source_sequence: 3,
            source_system: "enterprise".to_owned(),
            payload: AlmEvent::Correction {
                replaces_event_id: original.event_id.clone(),
                replacement: Box::new(replacement),
            },
        };

        let snapshot = replay(&[original, correction], &coordinate(3)).unwrap();
        assert_eq!(snapshot.positions["p1"].notional, 150.0);
    }

    #[test]
    fn digest_depends_on_bitemporal_coordinate() {
        let digest = DeterministicSnapshotDigest;
        let snapshot = AlmSnapshot::default();
        assert_ne!(
            digest.digest(&coordinate(1), &snapshot),
            digest.digest(&coordinate(2), &snapshot)
        );
    }
}
