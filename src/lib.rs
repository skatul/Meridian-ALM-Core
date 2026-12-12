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
    pub benchmark_index: BenchmarkIndex,
    pub booking_status: BookingStatus,
    pub repo_terms: Option<RepoTerms>,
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

#[derive(Clone, Debug, PartialEq)]
pub struct BenchmarkCurve {
    pub currency: String,
    pub benchmark: BenchmarkIndex,
    pub kind: CurveKind,
    pub points: Vec<YieldCurvePoint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BenchmarkIndex {
    Sofr,
    TermSofr1M,
    TermSofr3M,
    TermSofr6M,
    Estr,
    Euribor1M,
    Euribor3M,
    Euribor6M,
    Euribor12M,
    Sonia,
    Tona,
    Corra,
    Saron,
    Aonia,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveKind {
    Discount,
    Forward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepoRolloverFrequency {
    None,
    Overnight,
    Weekly,
    MonthEnd,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookingStatus {
    Booked,
    Shadow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BusinessDayConvention {
    Unadjusted,
    Following,
    ModifiedFollowing,
    Preceding,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BusinessCalendar {
    pub calendar_id: String,
    pub region: String,
    pub source: String,
    pub valid_from: String,
    pub valid_through: String,
    pub weekend_iso_days: BTreeSet<u8>,
    pub holiday_dates: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RepoTerms {
    pub rollover_frequency: RepoRolloverFrequency,
    pub rollover_period_days: u32,
    pub haircut_pct: f64,
    pub business_calendar_id: Option<String>,
    pub business_day_convention: BusinessDayConvention,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RepoCashflow {
    pub time_years: f64,
    pub interest_amount: f64,
    pub principal_amount: f64,
    pub rollover: bool,
}

pub fn adjust_business_date(
    date: &str,
    calendar: &BusinessCalendar,
    convention: BusinessDayConvention,
) -> Result<String, ReplayError> {
    let original_days = parse_iso_date(date)?;
    validate_business_calendar(calendar)?;
    let valid_from = parse_iso_date(&calendar.valid_from)?;
    let valid_through = parse_iso_date(&calendar.valid_through)?;
    if original_days < valid_from || original_days > valid_through {
        return Err(ReplayError {
            event_id: calendar.calendar_id.clone(),
            reason: format!("date {date} is outside calendar coverage"),
        });
    }
    if convention == BusinessDayConvention::Unadjusted || is_business_day(original_days, calendar)?
    {
        return Ok(date.to_owned());
    }
    let direction = if convention == BusinessDayConvention::Preceding {
        -1
    } else {
        1
    };
    let adjusted = find_business_day(original_days, direction, calendar)?;
    if convention == BusinessDayConvention::ModifiedFollowing
        && direction == 1
        && civil_from_days(adjusted).1 != civil_from_days(original_days).1
    {
        return Ok(format_iso_date(find_business_day(
            original_days,
            -1,
            calendar,
        )?));
    }
    Ok(format_iso_date(adjusted))
}

fn find_business_day(
    original_days: i64,
    direction: i64,
    calendar: &BusinessCalendar,
) -> Result<i64, ReplayError> {
    for offset in 1..=370 {
        let candidate = original_days + direction * offset;
        if is_business_day(candidate, calendar)? {
            return Ok(candidate);
        }
    }
    Err(ReplayError {
        event_id: calendar.calendar_id.clone(),
        reason: "no business date found within one year".to_owned(),
    })
}

fn is_business_day(days: i64, calendar: &BusinessCalendar) -> Result<bool, ReplayError> {
    let date = format_iso_date(days);
    if date < calendar.valid_from || date > calendar.valid_through {
        return Err(ReplayError {
            event_id: calendar.calendar_id.clone(),
            reason: format!("date {date} is outside calendar coverage"),
        });
    }
    let iso_weekday = (days + 3).rem_euclid(7) as u8 + 1;
    Ok(
        !calendar.weekend_iso_days.contains(&iso_weekday)
            && !calendar.holiday_dates.contains(&date),
    )
}

fn parse_iso_date(date: &str) -> Result<i64, ReplayError> {
    let parts = date
        .split('-')
        .map(str::parse::<i64>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| ReplayError {
            event_id: date.to_owned(),
            reason: "date must use YYYY-MM-DD format".to_owned(),
        })?;
    if parts.len() != 3 || date.len() != 10 {
        return Err(ReplayError {
            event_id: date.to_owned(),
            reason: "date must use YYYY-MM-DD format".to_owned(),
        });
    }
    let days = days_from_civil(parts[0], parts[1], parts[2]);
    if format_iso_date(days) != date {
        return Err(ReplayError {
            event_id: date.to_owned(),
            reason: "invalid calendar date".to_owned(),
        });
    }
    Ok(days)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - if month <= 2 { 1 } else { 0 };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let adjusted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * adjusted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

fn format_iso_date(days: i64) -> String {
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

fn validate_business_calendar(calendar: &BusinessCalendar) -> Result<(), ReplayError> {
    let invalid = |reason: &str| ReplayError {
        event_id: calendar.calendar_id.clone(),
        reason: reason.to_owned(),
    };
    if calendar.calendar_id.trim().is_empty()
        || calendar.region.trim().is_empty()
        || calendar.source.trim().is_empty()
        || calendar
            .weekend_iso_days
            .iter()
            .any(|day| !(1..=7).contains(day))
        || calendar.weekend_iso_days.len() == 7
    {
        return Err(invalid("invalid business calendar"));
    }
    let valid_from = parse_iso_date(&calendar.valid_from)?;
    let valid_through = parse_iso_date(&calendar.valid_through)?;
    if valid_through < valid_from
        || calendar.holiday_dates.iter().any(|holiday| {
            parse_iso_date(holiday)
                .map(|day| day < valid_from || day > valid_through)
                .unwrap_or(true)
        })
    {
        return Err(invalid("invalid business calendar coverage"));
    }
    Ok(())
}

pub fn interpolate_curve_rate(
    curve: &BenchmarkCurve,
    target_years: f64,
) -> Result<f64, ReplayError> {
    validate_curve(&YieldCurve {
        points: curve.points.clone(),
    })?;
    if !target_years.is_finite() || target_years < 0.0 {
        return Err(ReplayError {
            event_id: format!("{:?}", curve.benchmark),
            reason: "target tenor must be finite and non-negative".to_owned(),
        });
    }

    if target_years <= curve.points[0].years {
        return Ok(curve.points[0].rate_pct);
    }
    if target_years >= curve.points[curve.points.len() - 1].years {
        return Ok(curve.points[curve.points.len() - 1].rate_pct);
    }
    for pair in curve.points.windows(2) {
        if target_years <= pair[1].years {
            let weight = (target_years - pair[0].years) / (pair[1].years - pair[0].years);
            return Ok(pair[0].rate_pct + weight * (pair[1].rate_pct - pair[0].rate_pct));
        }
    }
    unreachable!("target tenor is bounded by the validated curve endpoints")
}

pub fn project_repo_cashflows(
    notional: f64,
    annual_rate_pct: f64,
    spread_bps: f64,
    maturity_years: f64,
    terms: &RepoTerms,
) -> Result<Vec<RepoCashflow>, ReplayError> {
    if terms.business_calendar_id.is_some() {
        return Err(ReplayError {
            event_id: "repo".to_owned(),
            reason: "use project_repo_cashflows_with_calendar for calendar-aware terms".to_owned(),
        });
    }
    if !notional.is_finite()
        || notional < 0.0
        || !annual_rate_pct.is_finite()
        || !spread_bps.is_finite()
        || !maturity_years.is_finite()
        || maturity_years <= 0.0
        || !(0.0..=100.0).contains(&terms.haircut_pct)
    {
        return Err(ReplayError {
            event_id: "repo".to_owned(),
            reason: "invalid repo projection inputs".to_owned(),
        });
    }

    let period_days = match terms.rollover_frequency {
        RepoRolloverFrequency::None => (maturity_years * 365.0).ceil() as u32,
        RepoRolloverFrequency::Overnight => 1,
        RepoRolloverFrequency::Weekly => 7,
        RepoRolloverFrequency::MonthEnd | RepoRolloverFrequency::Custom => {
            terms.rollover_period_days
        }
    };
    if period_days == 0 {
        return Err(ReplayError {
            event_id: "repo".to_owned(),
            reason: "rollover period must be positive".to_owned(),
        });
    }

    let total_days = (maturity_years * 365.0).ceil() as u32;
    let annual_rate = (annual_rate_pct + spread_bps / 100.0) / 100.0;
    let mut flows = Vec::new();
    let mut elapsed_days = 0;
    while elapsed_days < total_days {
        let period = period_days.min(total_days - elapsed_days);
        elapsed_days += period;
        let is_final = elapsed_days >= total_days;
        flows.push(RepoCashflow {
            time_years: elapsed_days as f64 / 365.0,
            interest_amount: notional * annual_rate * period as f64 / 360.0,
            principal_amount: if is_final { notional } else { 0.0 },
            rollover: !is_final,
        });
    }
    Ok(flows)
}

pub fn project_repo_cashflows_with_calendar(
    notional: f64,
    annual_rate_pct: f64,
    spread_bps: f64,
    start_date: &str,
    maturity_date: &str,
    terms: &RepoTerms,
    calendar: &BusinessCalendar,
) -> Result<Vec<RepoCashflow>, ReplayError> {
    let error = |reason: &str| ReplayError {
        event_id: "repo".to_owned(),
        reason: reason.to_owned(),
    };
    if !notional.is_finite()
        || notional < 0.0
        || !annual_rate_pct.is_finite()
        || !spread_bps.is_finite()
        || !(0.0..100.0).contains(&terms.haircut_pct)
    {
        return Err(error("invalid repo projection inputs"));
    }
    if terms.business_calendar_id.as_deref() != Some(calendar.calendar_id.as_str()) {
        return Err(error(
            "repo terms must reference the supplied business calendar",
        ));
    }

    let raw_start = parse_iso_date(start_date)?;
    let raw_maturity = parse_iso_date(maturity_date)?;
    let start = parse_iso_date(&adjust_business_date(
        start_date,
        calendar,
        terms.business_day_convention,
    )?)?;
    let maturity = parse_iso_date(&adjust_business_date(
        maturity_date,
        calendar,
        terms.business_day_convention,
    )?)?;
    if raw_maturity <= raw_start || maturity <= start {
        return Err(error("maturity date must be after start date"));
    }

    let mut flows = Vec::new();
    let annual_rate = (annual_rate_pct + spread_bps / 100.0) / 100.0;
    let mut period_start = start;
    let mut schedule_date = start;
    while period_start < maturity {
        let rolled_date = match terms.rollover_frequency {
            RepoRolloverFrequency::None => raw_maturity,
            RepoRolloverFrequency::Overnight => schedule_date + 1,
            RepoRolloverFrequency::Weekly => schedule_date + 7,
            RepoRolloverFrequency::Custom => {
                if terms.rollover_period_days == 0 {
                    return Err(error("rollover period must be positive"));
                }
                schedule_date + i64::from(terms.rollover_period_days)
            }
            RepoRolloverFrequency::MonthEnd => next_month_end(schedule_date),
        };
        schedule_date = rolled_date;
        let period_end = if rolled_date < raw_maturity {
            let adjusted = parse_iso_date(&adjust_business_date(
                &format_iso_date(rolled_date),
                calendar,
                terms.business_day_convention,
            )?)?;
            adjusted.min(maturity)
        } else {
            maturity
        };
        if period_end <= period_start && period_end < maturity {
            continue;
        }
        let period_days = period_end - period_start;
        if period_days <= 0 {
            return Err(error(
                "business calendar produced a non-advancing repo schedule",
            ));
        }
        let final_period = period_end == maturity;
        flows.push(RepoCashflow {
            time_years: (period_end - start) as f64 / 365.0,
            interest_amount: notional * annual_rate * period_days as f64 / 360.0,
            principal_amount: if final_period { notional } else { 0.0 },
            rollover: !final_period,
        });
        period_start = period_end;
    }
    Ok(flows)
}

fn next_month_end(days: i64) -> i64 {
    let (year, month, _) = civil_from_days(days);
    let first_of_next_month = if month == 12 {
        days_from_civil(year + 1, 1, 1)
    } else {
        days_from_civil(year, month + 1, 1)
    };
    let current_month_end = first_of_next_month - 1;
    if days < current_month_end {
        return current_month_end;
    }
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    days_from_civil(next_year, next_month, 1) - 1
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
    BusinessCalendarUpsert(BusinessCalendar),
    CurveUpsert {
        currency: String,
        benchmark: BenchmarkIndex,
        kind: CurveKind,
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
    pub curves: BTreeMap<(String, BenchmarkIndex), BenchmarkCurve>,
    pub business_calendars: BTreeMap<String, BusinessCalendar>,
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
        for ((currency, benchmark), curve) in &snapshot.curves {
            encoded.push_str(&format!(
                "|curve:{currency}:{benchmark:?}:{}",
                curve.points.len()
            ));
            for point in &curve.points {
                encoded.push_str(&format!(
                    ":{}:{:.12}:{:.12}",
                    point.tenor, point.years, point.rate_pct
                ));
            }
            for (calendar_id, calendar) in &snapshot.business_calendars {
                encoded.push_str(&format!(
                    "|business-calendar:{calendar_id}:{}:{}:{}:{}:{:?}:{:?}",
                    calendar.region,
                    calendar.source,
                    calendar.valid_from,
                    calendar.valid_through,
                    calendar.weekend_iso_days,
                    calendar.holiday_dates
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
        AlmEvent::BusinessCalendarUpsert(calendar) => {
            validate_business_calendar(calendar).map_err(|error| ReplayError {
                event_id: event.event_id.clone(),
                reason: error.reason,
            })?;
            snapshot
                .business_calendars
                .insert(calendar.calendar_id.clone(), calendar.clone());
        }
        AlmEvent::CurveUpsert {
            currency,
            benchmark,
            kind,
            curve,
        } => {
            validate_curve(curve)?;
            snapshot.curves.insert(
                (currency.clone(), *benchmark),
                BenchmarkCurve {
                    currency: currency.clone(),
                    benchmark: *benchmark,
                    kind: *kind,
                    points: curve.points.clone(),
                },
            );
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
                benchmark_index: BenchmarkIndex::Sofr,
                booking_status: BookingStatus::Booked,
                repo_terms: None,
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

    #[test]
    fn benchmark_curve_interpolates_rates() {
        let curve = BenchmarkCurve {
            currency: "USD".to_owned(),
            benchmark: BenchmarkIndex::Sofr,
            kind: CurveKind::Forward,
            points: vec![
                YieldCurvePoint {
                    tenor: "1M".to_owned(),
                    years: 1.0 / 12.0,
                    rate_pct: 4.0,
                },
                YieldCurvePoint {
                    tenor: "1Y".to_owned(),
                    years: 1.0,
                    rate_pct: 5.0,
                },
            ],
        };
        assert!((interpolate_curve_rate(&curve, 0.5).unwrap() - 4.4545).abs() < 0.001);
    }

    #[test]
    fn overnight_repo_rolls_until_final_principal_maturity() {
        let terms = RepoTerms {
            rollover_frequency: RepoRolloverFrequency::Overnight,
            rollover_period_days: 1,
            haircut_pct: 2.0,
            business_calendar_id: None,
            business_day_convention: BusinessDayConvention::Unadjusted,
        };
        let flows = project_repo_cashflows(100.0, 5.0, 10.0, 3.0 / 365.0, &terms).unwrap();
        assert_eq!(flows.len(), 3);
        assert!(flows[0].rollover);
        assert_eq!(flows[0].principal_amount, 0.0);
        assert!(!flows[2].rollover);
        assert_eq!(flows[2].principal_amount, 100.0);
    }

    #[test]
    fn business_day_adjustments_use_the_selected_regional_calendar() {
        let us_calendar = BusinessCalendar {
            calendar_id: "USD-NY".to_owned(),
            region: "US-NY".to_owned(),
            source: "test".to_owned(),
            valid_from: "2026-01-01".to_owned(),
            valid_through: "2026-12-31".to_owned(),
            weekend_iso_days: BTreeSet::from([6, 7]),
            holiday_dates: BTreeSet::from(["2026-01-19".to_owned()]),
        };
        let uk_calendar = BusinessCalendar {
            calendar_id: "GBP-LON".to_owned(),
            region: "UK-LON".to_owned(),
            source: "test".to_owned(),
            valid_from: "2026-01-01".to_owned(),
            valid_through: "2026-12-31".to_owned(),
            weekend_iso_days: BTreeSet::from([6, 7]),
            holiday_dates: BTreeSet::new(),
        };

        assert_eq!(
            adjust_business_date("2026-01-17", &us_calendar, BusinessDayConvention::Following,)
                .unwrap(),
            "2026-01-20"
        );
        assert_eq!(
            adjust_business_date("2026-01-17", &uk_calendar, BusinessDayConvention::Following,)
                .unwrap(),
            "2026-01-19"
        );
        assert_eq!(
            adjust_business_date(
                "2026-01-31",
                &us_calendar,
                BusinessDayConvention::ModifiedFollowing,
            )
            .unwrap(),
            "2026-01-30"
        );
    }

    #[test]
    fn repo_schedule_uses_calendar_holidays_for_roll_dates() {
        let calendar = BusinessCalendar {
            calendar_id: "USD-NY".to_owned(),
            region: "US-NY".to_owned(),
            source: "test".to_owned(),
            valid_from: "2026-01-01".to_owned(),
            valid_through: "2026-12-31".to_owned(),
            weekend_iso_days: BTreeSet::from([6, 7]),
            holiday_dates: BTreeSet::from(["2026-01-19".to_owned()]),
        };
        let terms = RepoTerms {
            rollover_frequency: RepoRolloverFrequency::Overnight,
            rollover_period_days: 1,
            haircut_pct: 2.0,
            business_calendar_id: Some("USD-NY".to_owned()),
            business_day_convention: BusinessDayConvention::Following,
        };

        let flows = project_repo_cashflows_with_calendar(
            100.0,
            5.0,
            0.0,
            "2026-01-16",
            "2026-01-22",
            &terms,
            &calendar,
        )
        .unwrap();

        assert_eq!(flows.len(), 3);
        assert!((flows[0].time_years - 4.0 / 365.0).abs() < f64::EPSILON);
        assert!(flows[0].rollover);
        assert_eq!(flows[2].principal_amount, 100.0);
    }
}
