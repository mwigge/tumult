//! The RTS 2024/1772 preset: the duration and service downtime criterion
//! of Art. 9(3), as data, and how the outage of a run reads against it.
//!
//! Under RTS 2024/1772 an incident is major when it affected critical
//! services and two or more criteria are met (Art. 8(1)(b)). Art. 9(3) is
//! one criterion with two limbs:
//!
//! | Limb | The limb is met when | For |
//! |---|---|---|
//! | Art. 9(3)(a) | the incident lasts longer than 24 hours | every service |
//! | Art. 9(3)(b) | the service is down longer than 2 hours | a service that supports critical or important functions (Art. 6(a)) |
//!
//! Meeting both limbs still counts once. So a run reads one criterion, and
//! never says an outage is major: the other criteria (clients, data, spread,
//! costs) are not in a run.
//!
//! A run gives the times to add up: the time to detect (when the first
//! burn-rate alert of the SLO would fire), the time to act (a house value,
//! [`TIME_TO_ACT_S`]) and the time to recover (the downtime the run saw).
//! Their sum is the downtime the outage would have, handled as fast as in
//! this run. A limb is met when that sum is longer than its limit. The time
//! left to act is the limit less the time to detect and the time to recover.
//!
//! A yes or no that is not known is `None`: whether the service supports
//! critical or important functions when the run does not say, and whether a
//! limb is met when no alert would detect the outage.

use serde::{Deserialize, Serialize};

/// The time to act a reading takes: 15 minutes.
pub const TIME_TO_ACT_S: f64 = 900.0;

/// What a limb of the preset measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncidentTime {
    /// From when the incident occurs until it is resolved (Art. 3(1)).
    Duration,
    /// From when the service is fully or partially unavailable until it is
    /// back at its level before the incident (Art. 3(2)).
    Downtime,
}

/// One limb of a criterion of RTS 2024/1772, with the paragraph it comes
/// from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limb {
    /// The paragraph, as a registry reference that
    /// [`LawRef::parse`](crate::compliance::LawRef::parse) reads, such as
    /// `rts1772.art9.3.a`.
    pub id: &'static str,
    /// The paragraph as a person cites it, such as `Art. 9(3)(a)`.
    pub paragraph: &'static str,
    pub measures: IncidentTime,
    /// The limb is met when the time is longer than this, in seconds.
    pub over_s: f64,
    /// Whether the limb holds only for an ICT service that supports
    /// critical or important functions (Art. 6(a)).
    pub critical_services_only: bool,
    /// What the limb says, in short.
    pub says: &'static str,
}

/// The limbs of the duration and service downtime criterion of RTS
/// 2024/1772, Art. 9(3).
pub const RTS_2024_1772: [Limb; 2] = [
    Limb {
        id: "rts1772.art9.3.a",
        paragraph: "Art. 9(3)(a)",
        measures: IncidentTime::Duration,
        over_s: 86_400.0,
        critical_services_only: false,
        says: "The incident lasts longer than 24 hours.",
    },
    Limb {
        id: "rts1772.art9.3.b",
        paragraph: "Art. 9(3)(b)",
        measures: IncidentTime::Downtime,
        over_s: 7_200.0,
        critical_services_only: true,
        says: "The service is down longer than 2 hours, for an ICT service that \
               supports critical or important functions.",
    },
];

/// How the outage of a run reads against one limb of the preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimbReading {
    /// The paragraph of the limb, as [`Limb::id`] names it.
    pub limb: String,
    /// The limit of the limb, in seconds.
    pub over_s: f64,
    /// Whether the limb holds for the service.
    pub applies: Option<bool>,
    /// The limit less the time to detect and the time to recover: how long
    /// the team may take to act before the outage passes the limit. Below 0
    /// when it passes the limit however fast the team acts. `None` when no
    /// alert of the SLO would detect the outage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_left_to_act_s: Option<f64>,
    /// Whether the outage, handled as fast as in the run, passes the limit
    /// of a limb that holds.
    pub met: Option<bool>,
}

/// How the outage of a run reads against the preset: the times it adds up
/// and each limb.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RtsReading {
    /// Whether the service supports critical or important functions, from
    /// the criticality of the target of the run.
    pub critical_service: Option<bool>,
    /// When the first burn-rate alert of the SLO would fire, from the start
    /// of the outage, at the error share the run saw. `None` when no alert
    /// would fire at that share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_to_detect_s: Option<f64>,
    /// The alert that would fire first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detected_by: Option<String>,
    /// The time the team needs to start the fix, as the reading takes it.
    pub time_to_act_s: f64,
    /// The downtime the run saw: from the outage seen to the recovery seen.
    pub time_to_recover_s: f64,
    /// The time to detect, the time to act and the time to recover added
    /// up. `None` when no alert would detect the outage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projected_downtime_s: Option<f64>,
    /// Each limb of [`RTS_2024_1772`], in its order.
    pub limbs: Vec<LimbReading>,
    /// Whether the criterion of Art. 9(3) is met: one limb is enough.
    pub criterion_met: Option<bool>,
}

/// What a reading needs to know of an outage.
#[derive(Debug, Clone, PartialEq)]
pub struct Outage {
    /// Whether the service supports critical or important functions.
    pub critical_service: Option<bool>,
    /// When the first alert would fire, in seconds from the start of the
    /// outage, and the name of the alert.
    pub detected: Option<(f64, String)>,
    /// The time the team needs to start the fix.
    pub time_to_act_s: f64,
    /// The downtime the run saw.
    pub time_to_recover_s: f64,
}

/// Read `outage` against the limbs of [`RTS_2024_1772`].
#[must_use]
pub fn read_rts(outage: &Outage) -> RtsReading {
    let detect_s = outage.detected.as_ref().map(|(seconds, _)| *seconds);
    let projected = detect_s.map(|detect| detect + outage.time_to_act_s + outage.time_to_recover_s);
    let limbs: Vec<LimbReading> = RTS_2024_1772
        .iter()
        .map(|limb| read_limb(limb, outage, detect_s, projected))
        .collect();
    RtsReading {
        critical_service: outage.critical_service,
        time_to_detect_s: detect_s,
        detected_by: outage.detected.as_ref().map(|(_, name)| name.clone()),
        time_to_act_s: outage.time_to_act_s,
        time_to_recover_s: outage.time_to_recover_s,
        projected_downtime_s: projected,
        criterion_met: any_met(limbs.iter().map(|limb| limb.met)),
        limbs,
    }
}

fn read_limb(
    limb: &Limb,
    outage: &Outage,
    detect_s: Option<f64>,
    projected: Option<f64>,
) -> LimbReading {
    let applies = if limb.critical_services_only {
        outage.critical_service
    } else {
        Some(true)
    };
    LimbReading {
        limb: limb.id.to_string(),
        over_s: limb.over_s,
        applies,
        time_left_to_act_s: detect_s.map(|detect| limb.over_s - detect - outage.time_to_recover_s),
        met: both(applies, projected.map(|total| total > limb.over_s)),
    }
}

/// No when either is no, yes when both are yes, else not known.
fn both(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

/// Yes when one is yes, no when every one is no, else not known.
fn any_met(values: impl Iterator<Item = Option<bool>>) -> Option<bool> {
    let mut found = Some(false);
    for value in values {
        match value {
            Some(true) => return Some(true),
            None => found = None,
            Some(false) => {}
        }
    }
    found
}

/// Whether the criticality of a target names a service that supports
/// critical or important functions: `critical` or `important`. `None` when
/// the run names no criticality.
#[must_use]
pub fn supports_critical_functions(criticality: Option<&str>) -> Option<bool> {
    let tier = criticality?.trim().to_ascii_lowercase();
    Some(matches!(tier.as_str(), "critical" | "important"))
}
