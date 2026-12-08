//! Where the events of an SLI come from, besides the spans of the lake:
//! the probe samples of a run, and the points of a request-duration
//! histogram.
//!
//! A run has no spans of the service, but each probe sample is one request
//! to it. So each sample is one event, and the probe stands for the
//! operation: the operations of the SLO name the probes it reads.

use super::evaluate::{CountSeries, EventCounts, Slice};
use super::{GoodEvents, Sli};
use crate::types::{Journal, ProbeSample};

/// The events of a run that an SLO reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunEvents {
    /// One event for each sample read.
    pub series: CountSeries,
    /// The probes whose samples were read, each once, in the order of
    /// their first sample.
    pub probes: Vec<String>,
    /// When the events end: the end of the run, or its last sample read
    /// when that is later.
    pub end_ns: i64,
}

/// The probe samples of `journal` as the events of `sli`. The samples read
/// are those of the probes `probes` names; without any, those the
/// operations of the SLI name; without those either, every sample.
///
/// An availability event is good when its sample passed. A latency event
/// is good when its sample took at most the threshold, whether it passed
/// or not: a latency SLI judges the time only.
#[must_use]
pub fn run_events(journal: &Journal, sli: &Sli, probes: &[String]) -> RunEvents {
    let names = if probes.is_empty() {
        sli.operations()
    } else {
        probes
    };
    let read: Vec<&ProbeSample> = journal
        .probe_samples
        .iter()
        .filter(|sample| names.is_empty() || names.contains(&sample.probe))
        .collect();
    let mut seen: Vec<String> = Vec::new();
    for sample in &read {
        if !seen.contains(&sample.probe) {
            seen.push(sample.probe.clone());
        }
    }
    let end_ns = read
        .iter()
        .map(|sample| sample.ts_ns)
        .fold(journal.ended_at_ns, i64::max);
    let series = CountSeries::events(read.iter().map(|sample| Slice {
        start_ns: sample.ts_ns,
        counts: sample_counts(sample, *sli.good()),
    }));
    RunEvents {
        series,
        probes: seen,
        end_ns,
    }
}

/// One sample as one valid event, good or not by `good`.
fn sample_counts(sample: &ProbeSample, good: GoodEvents) -> EventCounts {
    let is_good = match good {
        GoodEvents::Available { .. } => sample.ok,
        GoodEvents::FastEnough { threshold_ms } => {
            sample.duration_ms <= u64::from(threshold_ms.get())
        }
    };
    EventCounts::at_most(u64::from(is_good), 1)
}

/// One point of a request-duration histogram, as `OpenTelemetry` sends it.
/// The bounds of its buckets are in seconds, the unit `OpenTelemetry` gives
/// every duration.
#[derive(Debug, Clone, PartialEq)]
pub struct HistogramPoint {
    /// The HTTP status code of the requests of the point, when it names
    /// one.
    pub http_status: Option<i64>,
    /// How many requests the point counts.
    pub count: u64,
    /// The requests of each bucket: one bucket more than there are bounds,
    /// the last one above the highest bound.
    pub bucket_counts: Vec<u64>,
    /// The upper bound of each bucket but the last, in seconds.
    pub bounds_s: Vec<f64>,
}

impl HistogramPoint {
    /// The good and the valid events of the point by `good`.
    ///
    /// Availability: every request is valid, and all are good unless the
    /// point names a status at or above the bound.
    ///
    /// Latency: the requests of the buckets whose upper bound is at most
    /// the threshold are good. A threshold between two bounds goes down to
    /// the lower one, so a request counts good only when it surely took at
    /// most the threshold. A point without buckets says nothing of the
    /// time: it has no event.
    #[must_use]
    pub fn counts(&self, good: &GoodEvents) -> EventCounts {
        match good {
            GoodEvents::Available { http_status_below } => {
                let failed = matches!(
                    (self.http_status, http_status_below),
                    (Some(status), Some(bound)) if status >= i64::from(*bound)
                );
                EventCounts::at_most(if failed { 0 } else { self.count }, self.count)
            }
            GoodEvents::FastEnough { threshold_ms } => self.fast(threshold_ms.get()),
        }
    }

    fn fast(&self, threshold_ms: u32) -> EventCounts {
        if self.bucket_counts.is_empty() {
            return EventCounts::default();
        }
        let limit_s = f64::from(threshold_ms) / 1_000.0;
        let good = self
            .bucket_counts
            .iter()
            .zip(&self.bounds_s)
            .filter(|(_, bound)| **bound <= limit_s)
            .fold(0_u64, |sum, (requests, _)| sum.saturating_add(*requests));
        EventCounts::at_most(good, self.count)
    }
}
