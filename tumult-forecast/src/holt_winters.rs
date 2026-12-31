//! The built-in provider: additive Holt-Winters when the context is long
//! enough to show a season, and otherwise the best of a level, a straight
//! line and Holt's additive trend. Pure, closed-form, deterministic.
//!
//! The smoothing parameters come from a small grid search that minimises
//! the one-step-ahead squared error, so the same context always yields the
//! same fit. Between the three without a season the lowest Akaike
//! information criterion decides: Holt's trend follows the last few points,
//! so on noise alone it runs off in some direction, and it has to explain
//! more than the simpler two do. A climb that began a short while ago can
//! read as a level for that reason.
//!
//! The band is empirical: the quantiles of the one-step residuals, centred
//! on the point forecast and widened with the lead time as fast as the
//! error of the fit grows. Gaps (`NaN`) are linearly interpolated for the fit and do not
//! count towards the history or the band: a filled-in value has no noise.
//! What lies before the first observed point is not part of the context.
//!
//! A constant or exactly periodic context leaves no residuals, so that band
//! would be a line. It is widened to the context's [`crate::band::floor`]
//! and the forecast is marked [`Forecast::degenerate_band`].
//!
//! Short contexts — fewer than [`MIN_HISTORY`] observed points — get a flat
//! forecast at the mean with a band from the few residuals there are, and
//! [`Forecast::insufficient_history`] set. The band is still drawn, but
//! nobody should read much into it.

use crate::MIN_HISTORY;
use crate::{band, stats};
use crate::{validate, Forecast, ForecastError, ForecastProvider, ForecastRequest, Provenance};

/// Longest season the auto-detector considers, in steps.
const MAX_PERIOD: usize = 512;
/// Autocorrelation a lag must reach to count as a season.
const SEASON_ACF: f64 = 0.5;
const ALPHAS: [f64; 5] = [0.1, 0.3, 0.5, 0.7, 0.9];
const BETAS: [f64; 4] = [0.05, 0.1, 0.2, 0.3];
const GAMMAS: [f64; 3] = [0.1, 0.3, 0.5];

/// How the provider treats seasonality.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Seasonality {
    /// Detect a period from the autocorrelation when the context holds at
    /// least three of them.
    #[default]
    Auto,
    /// Trend only.
    Off,
    /// A known period in steps (used when the context holds at least two).
    Period(usize),
}

/// The Holt-Winters provider. See the module docs.
#[derive(Debug, Clone, Copy)]
pub struct HoltWinters {
    seasonality: Seasonality,
    min_history: usize,
}

impl Default for HoltWinters {
    fn default() -> Self {
        Self {
            seasonality: Seasonality::Auto,
            min_history: MIN_HISTORY,
        }
    }
}

impl HoltWinters {
    /// Auto-detected seasonality, the default [`MIN_HISTORY`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Override the seasonality handling.
    #[must_use]
    pub fn with_seasonality(mut self, seasonality: Seasonality) -> Self {
        self.seasonality = seasonality;
        self
    }

    /// The provenance every forecast from this provider carries.
    #[must_use]
    pub fn provenance() -> Provenance {
        Provenance {
            model: "holt-winters".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            weights_hash: "none".into(),
        }
    }

    fn period_for(&self, values: &[f64]) -> Option<usize> {
        match self.seasonality {
            Seasonality::Off => None,
            Seasonality::Auto => detect_period(values),
            Seasonality::Period(p) => (p >= 2 && values.len() >= 2 * p).then_some(p),
        }
    }
}

impl ForecastProvider for HoltWinters {
    fn forecast(&self, request: &ForecastRequest<'_>) -> Result<Forecast, ForecastError> {
        validate(request)?;
        let context_points = request.context.iter().filter(|v| v.is_finite()).count();
        let first = request.context.iter().position(|v| v.is_finite());
        let context = &request.context[first.unwrap_or(0)..];
        let values = fill_gaps(context);
        let fit = if context_points < self.min_history {
            Fit::flat(&values).without_gaps(context)
        } else {
            best_fit(&values, context, self.period_for(&values))
        };
        let mut forecast = Forecast {
            levels: request.levels.to_vec(),
            quantiles: fit.quantiles(request.horizon, request.levels),
            context_points,
            insufficient_history: context_points < self.min_history,
            degenerate_band: false,
            provenance: Self::provenance(),
        };
        forecast.apply_band_floor(band::floor(request.context));
        Ok(forecast)
    }

    fn model(&self) -> &'static str {
        "holt-winters"
    }
}

/// A fitted smoothing state ready to extrapolate.
struct Fit {
    level: f64,
    trend: f64,
    /// Seasonal components indexed by `t % period`; empty when not seasonal.
    seasonal: Vec<f64>,
    /// Position of the first forecast step in the seasonal cycle.
    next_index: usize,
    residuals: Vec<f64>,
    /// How much the variance of the error grows with each step ahead, as a
    /// share of that of the first step: 1 is a random walk.
    growth: f64,
}

impl Fit {
    /// A flat forecast at the mean for short contexts.
    fn flat(values: &[f64]) -> Self {
        let mean = stats::mean(values);
        Self {
            level: mean,
            trend: 0.0,
            seasonal: Vec::new(),
            next_index: 0,
            residuals: values.iter().map(|v| v - mean).collect(),
            growth: 1.0,
        }
    }

    /// The fit without the residuals of the gaps in `context`. The last
    /// residual is the one of the last step.
    fn without_gaps(mut self, context: &[f64]) -> Self {
        let first = context.len().saturating_sub(self.residuals.len());
        let read = context[first..].iter().map(|v| v.is_finite());
        let of_readings = self.residuals.iter().zip(read);
        self.residuals = of_readings
            .filter_map(|(residual, is_read)| is_read.then_some(*residual))
            .collect();
        self
    }

    /// The Akaike information criterion of a fit with `parameters` of them,
    /// for a series of the size `scale`. An error below float noise is none.
    fn criterion(&self, parameters: usize, scale: f64) -> f64 {
        let count = lead(self.residuals.len());
        let noise = (scale * band::NOISE_FRACTION).powi(2);
        count * (self.sse() / count + noise).ln() + 2.0 * lead(parameters)
    }

    fn sse(&self) -> f64 {
        self.residuals.iter().map(|r| r * r).sum()
    }

    fn point(&self, h: usize) -> f64 {
        let seasonal = if self.seasonal.is_empty() {
            0.0
        } else {
            self.seasonal[(self.next_index + h - 1) % self.seasonal.len()]
        };
        self.level + lead(h) * self.trend + seasonal
    }

    /// `quantiles[step][level]`: the point forecast plus the residual
    /// quantile offsets, widened as the error grows.
    fn quantiles(&self, horizon: usize, levels: &[f64]) -> Vec<Vec<f64>> {
        let centre = stats::quantile(&self.residuals, 0.5);
        let offsets: Vec<f64> = levels
            .iter()
            .map(|l| stats::quantile(&self.residuals, *l) - centre)
            .collect();
        (1..=horizon)
            .map(|h| {
                let point = self.point(h);
                let widen = (1.0 + lead(h - 1) * self.growth).sqrt();
                offsets.iter().map(|o| point + o * widen).collect()
            })
            .collect()
    }
}

#[allow(clippy::cast_precision_loss)] // horizons are far below 2^52
fn lead(h: usize) -> f64 {
    h as f64
}

/// Linear interpolation across gaps; leading and trailing gaps take the
/// nearest observed value. The caller guarantees at least one finite point.
fn fill_gaps(context: &[f64]) -> Vec<f64> {
    let mut out = context.to_vec();
    let first = out.iter().position(|v| v.is_finite());
    let Some(first) = first else {
        return out;
    };
    for v in &mut out[..first] {
        *v = context[first];
    }
    let mut last = first;
    for i in first + 1..out.len() {
        if !out[i].is_finite() {
            continue;
        }
        let gap = i - last;
        if gap > 1 {
            let (a, b) = (out[last], out[i]);
            for (k, v) in out[last + 1..i].iter_mut().enumerate() {
                *v = a + (b - a) * lead(k + 1) / lead(gap);
            }
        }
        last = i;
    }
    let tail = out[last];
    for v in &mut out[last + 1..] {
        *v = tail;
    }
    out
}

/// The lag with the strongest autocorrelation above [`SEASON_ACF`] that is
/// also a local maximum, when the context holds at least three periods.
fn detect_period(values: &[f64]) -> Option<usize> {
    let n = values.len();
    let max_lag = (n / 3).min(MAX_PERIOD);
    if max_lag < 2 {
        return None;
    }
    let mean = stats::mean(values);
    let var: f64 = values.iter().map(|v| (v - mean) * (v - mean)).sum();
    if var <= f64::EPSILON {
        return None;
    }
    let acf = |lag: usize| -> f64 {
        values[..n - lag]
            .iter()
            .zip(&values[lag..])
            .map(|(a, b)| (a - mean) * (b - mean))
            .sum::<f64>()
            / var
    };
    let acfs: Vec<f64> = (0..=max_lag + 1).map(acf).collect();
    let mut best: Option<(usize, f64)> = None;
    for lag in 2..=max_lag {
        let here = acfs[lag];
        let is_peak = here >= acfs[lag - 1] && here >= acfs[lag + 1];
        if here > SEASON_ACF && is_peak && best.is_none_or(|(_, b)| here > b) {
            best = Some((lag, here));
        }
    }
    best.map(|(lag, _)| lag)
}

/// The first of `fits` with the lowest one-step SSE, so that the search is
/// deterministic.
fn closest(fits: impl Iterator<Item = Fit>) -> Option<Fit> {
    fits.reduce(|best, fit| if fit.sse() < best.sse() { fit } else { best })
}

/// The best fit of `values`, the `context` with its gaps filled in. The gaps
/// have no say in it.
fn best_fit(values: &[f64], context: &[f64], period: Option<usize>) -> Fit {
    let smoothing = || ALPHAS.into_iter().flat_map(|a| BETAS.map(|b| (a, b)));
    if let Some(m) = period {
        let fits = smoothing().flat_map(|(alpha, beta)| {
            GAMMAS.map(|gamma| fit_seasonal(values, m, alpha, beta, gamma).without_gaps(context))
        });
        return closest(fits).unwrap_or_else(|| Fit::flat(values));
    }
    let level = ALPHAS.map(|alpha| fit_level(values, alpha).without_gaps(context));
    let trend = smoothing().map(|(alpha, beta)| fit_trend(values, alpha, beta));
    // The parameters of each: its smoothing, and what it starts from.
    let candidates = [
        (closest(level.into_iter()), 2),
        (fit_line(context), 2),
        (closest(trend.map(|fit| fit.without_gaps(context))), 4),
    ];
    let scale = stats::mean(&values.iter().map(|v| v.abs()).collect::<Vec<f64>>());
    candidates
        .into_iter()
        .filter_map(|(fit, parameters)| {
            let fit = fit?;
            Some((fit.criterion(parameters, scale), fit))
        })
        .reduce(|best, next| if next.0 < best.0 { next } else { best })
        .map_or_else(|| Fit::flat(values), |(_, fit)| fit)
}

/// Simple exponential smoothing: a level and no trend.
fn fit_level(y: &[f64], alpha: f64) -> Fit {
    let mut level = y[0];
    let mut residuals = Vec::with_capacity(y.len());
    for &obs in &y[1..] {
        residuals.push(obs - level);
        level += alpha * (obs - level);
    }
    Fit {
        level,
        trend: 0.0,
        seasonal: Vec::new(),
        next_index: 0,
        residuals,
        growth: alpha * alpha,
    }
}

/// The straight line of least squares through the observed points. `None`
/// for fewer than two of them.
fn fit_line(context: &[f64]) -> Option<Fit> {
    let read: Vec<(f64, f64)> = context
        .iter()
        .enumerate()
        .filter(|(_, v)| v.is_finite())
        .map(|(i, v)| (lead(i), *v))
        .collect();
    let count = lead(read.len());
    let middle = read.iter().map(|(x, _)| x).sum::<f64>() / count;
    let mean = read.iter().map(|(_, v)| v).sum::<f64>() / count;
    let spread: f64 = read.iter().map(|(x, _)| (x - middle).powi(2)).sum();
    if spread <= 0.0 {
        return None;
    }
    let together: f64 = read.iter().map(|(x, v)| (x - middle) * (v - mean)).sum();
    let trend = together / spread;
    let at = |x: f64| mean + trend * (x - middle);
    Some(Fit {
        level: at(lead(context.len() - 1)),
        trend,
        seasonal: Vec::new(),
        next_index: 0,
        residuals: read.iter().map(|(x, v)| v - at(*x)).collect(),
        growth: count.recip(),
    })
}

/// Holt's linear (additive trend) smoothing.
fn fit_trend(y: &[f64], alpha: f64, beta: f64) -> Fit {
    let mut level = y[0];
    let mut trend = y.get(1).map_or(0.0, |y1| y1 - y[0]);
    let mut residuals = Vec::with_capacity(y.len());
    for &obs in &y[1..] {
        let predicted = level + trend;
        residuals.push(obs - predicted);
        let next_level = alpha * obs + (1.0 - alpha) * predicted;
        trend = beta * (next_level - level) + (1.0 - beta) * trend;
        level = next_level;
    }
    if residuals.is_empty() {
        residuals.push(0.0);
    }
    Fit {
        level,
        trend,
        seasonal: Vec::new(),
        next_index: 0,
        residuals,
        growth: 1.0,
    }
}

/// Additive Holt-Winters with period `m` (`y.len() >= 2 * m`).
fn fit_seasonal(y: &[f64], m: usize, alpha: f64, beta: f64, gamma: f64) -> Fit {
    let first = stats::mean(&y[..m]);
    let second = stats::mean(&y[m..2 * m]);
    let mut level = first;
    let mut trend = (second - first) / lead(m);
    let mut seasonal: Vec<f64> = y[..m].iter().map(|v| v - first).collect();
    let mut residuals = Vec::with_capacity(y.len());
    for (t, &obs) in y.iter().enumerate().skip(m) {
        let s = t % m;
        let predicted = level + trend + seasonal[s];
        residuals.push(obs - predicted);
        let next_level = alpha * (obs - seasonal[s]) + (1.0 - alpha) * (level + trend);
        trend = beta * (next_level - level) + (1.0 - beta) * trend;
        seasonal[s] = gamma * (obs - next_level) + (1.0 - gamma) * seasonal[s];
        level = next_level;
    }
    Fit {
        level,
        trend,
        seasonal,
        next_index: y.len() % m,
        residuals,
        growth: 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    fn run(context: &[f64], horizon: usize) -> Forecast {
        HoltWinters::new()
            .forecast(&ForecastRequest::new(context, horizon))
            .unwrap()
    }

    #[test]
    fn linear_trend_is_continued_with_ordered_widening_bands() {
        let context: Vec<f64> = (0..40).map(|i| 10.0 + 0.5 * lead(i)).collect();
        let f = run(&context, 5);
        assert_eq!(f.horizon(), 5);
        assert!(!f.insufficient_history);
        assert_eq!(f.context_points, 40);
        let median = f.median();
        for (h, m) in median.iter().enumerate() {
            let expected = 10.0 + 0.5 * lead(40 + h);
            assert!(close(*m, expected, 0.5), "step {h}: {m} vs {expected}");
        }
        let (lo, hi) = f.band(0.1, 0.9).unwrap();
        for h in 0..5 {
            assert!(lo[h] <= median[h] && median[h] <= hi[h]);
        }
        assert!(hi[4] - lo[4] >= hi[0] - lo[0], "band widens with lead time");
        assert_eq!(f.provenance.model, "holt-winters");
        assert_eq!(f.provenance.weights_hash, "none");
    }

    #[test]
    fn seasonal_context_is_detected_and_followed() {
        let period = 12;
        let context: Vec<f64> = (0..72)
            .map(|i| 100.0 + 20.0 * (lead(i) * std::f64::consts::TAU / lead(period)).sin())
            .collect();
        assert_eq!(detect_period(&context), Some(period));
        let f = run(&context, period);
        let median = f.median();
        for (h, m) in median.iter().enumerate() {
            let expected =
                100.0 + 20.0 * (lead(72 + h) * std::f64::consts::TAU / lead(period)).sin();
            assert!(close(*m, expected, 6.0), "step {h}: {m} vs {expected}");
        }
        let off = HoltWinters::new()
            .with_seasonality(Seasonality::Off)
            .forecast(&ForecastRequest::new(&context, period))
            .unwrap();
        assert_ne!(off.median(), median, "trend-only ignores the season");
    }

    #[test]
    fn short_context_is_flagged_and_flat_at_the_mean() {
        let f = run(&[1.0, 2.0, 3.0, 4.0, 5.0], 3);
        assert!(f.insufficient_history);
        assert_eq!(f.context_points, 5);
        for m in f.median() {
            assert!(close(m, 3.0, 1e-9));
        }
        let single = run(&[7.0], 2);
        assert!(single.insufficient_history);
        assert!(single.degenerate_band, "one point has no spread");
        let (lo, hi) = single.band(0.1, 0.9).unwrap();
        assert!(close(lo[0], 6.993, 1e-9) && close(hi[0], 7.007, 1e-9));
    }

    #[test]
    fn a_constant_context_gets_a_floored_band_and_says_so() {
        // An HTTP status probe: 200 every time.
        let f = run(&[200.0; 40], 4);
        assert!(f.degenerate_band);
        let median = f.median();
        let (lo, hi) = f.band(0.1, 0.9).unwrap();
        for h in 0..4 {
            assert!(close(median[h], 200.0, 1e-9));
            assert!(close(hi[h] - lo[h], 0.4, 1e-9), "0.1 % of 200 each way");
        }
    }

    #[test]
    fn an_exactly_periodic_context_gets_a_floored_band() {
        let context: Vec<f64> = (0..60).map(|i| 300.0 + 5.0 * lead(i % 3)).collect();
        let f = run(&context, 6);
        assert!(f.degenerate_band, "an exact season leaves no residuals");
        let (lo, hi) = f.band(0.1, 0.9).unwrap();
        for h in 0..6 {
            let half = (hi[h] - lo[h]) / 2.0;
            assert!(half >= 2.5 - 1e-9, "half the 5-unit resolution: {half}");
            assert!(half < 10.0, "a floor, not a guess: {half}");
        }
    }

    #[test]
    fn a_noisy_context_keeps_its_own_band() {
        // Deterministic pseudo-noise (an LCG): spread, but no season.
        let mut state: u64 = 7;
        let context: Vec<f64> = (0..50)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                100.0 + f64::from(u8::try_from((state >> 56) & 0x0f).unwrap_or(0)) * 0.5
            })
            .collect();
        assert!(!run(&context, 8).degenerate_band);
    }

    #[test]
    fn gaps_are_interpolated_and_not_counted() {
        let filled = fill_gaps(&[f64::NAN, 1.0, f64::NAN, f64::NAN, 4.0, f64::NAN]);
        assert_eq!(filled, vec![1.0, 1.0, 2.0, 3.0, 4.0, 4.0]);
        let mut context: Vec<f64> = (0..30).map(|i| 5.0 + 0.1 * lead(i)).collect();
        context[3] = f64::NAN;
        context[17] = f64::NAN;
        let f = run(&context, 2);
        assert_eq!(f.context_points, 28);
        assert!(f.median().iter().all(|m| m.is_finite()));
    }

    /// Readings around 100 that move by up to 7 each way, with no season.
    fn noisy(count: usize) -> Vec<f64> {
        noise_of(7, count)
    }

    fn noise_of(seed: u64, count: usize) -> Vec<f64> {
        let mut state = seed;
        (0..count)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                93.0 + f64::from(u8::try_from((state >> 56) & 0x0f).unwrap_or(0))
            })
            .collect()
    }

    /// A service that began to send ten minutes ago has fifty empty minutes
    /// before that. Filled in, they are fifty readings with no noise at all,
    /// and the band shrinks to nothing.
    #[test]
    fn the_time_before_the_first_reading_changes_nothing() {
        let readings = noisy(60);
        let mut late = vec![f64::NAN; 300];
        late.extend(&readings);

        assert_eq!(run(&late, 12), run(&readings, 12));
    }

    /// A step without a reading is filled in with a straight line, which has
    /// no noise: it must not make the band look surer than the readings are.
    #[test]
    fn a_gap_does_not_narrow_the_band() {
        let width = |f: &Forecast| {
            let (lower, upper) = f.band(0.1, 0.9).unwrap();
            upper[0] - lower[0]
        };
        let whole = noisy(120);
        let mut gapped = whole.clone();
        gapped[30..110].fill(f64::NAN);

        let (whole, gapped) = (run(&whole, 1), run(&gapped, 1));

        assert!(!gapped.degenerate_band);
        assert!(
            width(&gapped) > 0.5 * width(&whole),
            "{} against {}",
            width(&gapped),
            width(&whole)
        );
    }

    /// The answer time of a calm service has noise and no direction. A line
    /// drawn through its last few readings ends far away.
    #[test]
    fn a_series_with_no_direction_stays_where_it_is() {
        for seed in 1..=40 {
            let last = run(&noise_of(seed, 150), 90).median()[89];
            assert!(close(last, 100.0, 8.0), "seed {seed}: {last}");
        }
    }

    #[test]
    fn a_series_that_climbs_through_its_noise_goes_on_climbing() {
        for seed in 1..=40 {
            let context: Vec<f64> = noise_of(seed, 150)
                .iter()
                .enumerate()
                .map(|(i, v)| v + 0.5 * lead(i))
                .collect();
            let last = run(&context, 90).median()[89];
            assert!(
                close(last, 100.0 + 0.5 * 239.0, 12.0),
                "seed {seed}: {last}"
            );
        }
    }

    /// The new level is the one that counts, not a line from the old to it.
    #[test]
    fn a_step_to_another_level_is_not_a_climb() {
        for seed in 1..=40 {
            let context: Vec<f64> = noise_of(seed, 150)
                .iter()
                .enumerate()
                .map(|(i, v)| if i < 100 { *v } else { v + 60.0 })
                .collect();
            let last = run(&context, 90).median()[89];
            assert!(close(last, 160.0, 12.0), "seed {seed}: {last}");
        }
    }

    /// The band is said to hold eight of ten readings, also far ahead.
    #[test]
    fn the_band_of_a_calm_series_holds_about_eight_of_ten_readings() {
        let (mut inside, mut all) = (0.0, 0.0);
        for seed in 1..=40 {
            let whole = noise_of(seed, 240);
            let f = run(&whole[..150], 90);
            let (lower, upper) = f.band(0.1, 0.9).unwrap();
            for (i, v) in whole[150..].iter().enumerate() {
                all += 1.0;
                inside += f64::from(u8::from((lower[i]..=upper[i]).contains(v)));
            }
        }
        let share = inside / all;
        assert!((0.75..=0.93).contains(&share), "{share}");
    }

    /// A fit at `level` that was off by `residuals`.
    fn fit(level: f64, residuals: &[f64], growth: f64) -> Fit {
        Fit {
            residuals: residuals.to_vec(),
            growth,
            ..Fit::flat(&[level])
        }
    }

    #[test]
    fn eight_readings_are_enough_for_a_direction_and_seven_are_not() {
        let climb: Vec<f64> = (0..8).map(lead).collect();
        assert!(close(run(&climb, 1).median()[0], 8.0, 1e-6));
        assert!(close(run(&climb[..7], 1).median()[0], 3.0, 1e-6));
    }

    #[test]
    fn a_fit_pays_for_its_error_and_for_its_parameters() {
        // Two residuals, a mean square of 5, and noise of 1 at this scale.
        let criterion = fit(0.0, &[1.0, 3.0], 1.0).criterion(3, 1e9);
        assert!(close(criterion, 2.0 * 6.0_f64.ln() + 6.0, 1e-9));
    }

    #[test]
    fn the_band_is_as_wide_as_the_residuals_and_grows_from_the_second_step() {
        let steps = fit(10.0, &[-1.0, 0.0, 1.0], 3.0).quantiles(2, &[0.0, 1.0]);
        assert_eq!(steps, [[9.0, 11.0], [8.0, 12.0]]);
    }

    #[test]
    fn the_first_of_the_closest_fits_is_taken() {
        let fits = [(1.0, 2.0), (2.0, 1.0), (3.0, 1.0), (4.0, 3.0)];
        let fits = fits.map(|(level, off)| fit(level, &[off], 1.0));
        let level = closest(fits.into_iter()).map(|fit| fit.level);
        assert_eq!(level, Some(2.0));
    }

    #[test]
    fn a_level_is_less_sure_ahead_the_faster_it_follows() {
        assert!(close(fit_level(&[1.0, 2.0], 0.5).growth, 0.25, 1e-12));
    }

    #[test]
    fn a_line_goes_through_the_readings_to_the_last_step() {
        // 1 + 2x, with a step missing inside and one at the end.
        let line = fit_line(&[1.0, f64::NAN, 5.0, 7.0, f64::NAN]).unwrap();
        assert!(close(line.trend, 2.0, 1e-9));
        assert!(close(line.level, 9.0, 1e-9));
        assert!(line.residuals.iter().all(|r| close(*r, 0.0, 1e-9)));
        assert!(fit_line(&[1.0]).is_none());
    }

    #[test]
    fn same_input_same_output() {
        let context: Vec<f64> = (0..50)
            .map(|i| (lead(i) * 0.7).sin() * 3.0 + lead(i))
            .collect();
        assert_eq!(run(&context, 8), run(&context, 8));
    }

    #[test]
    fn custom_levels_and_request_errors() {
        let context: Vec<f64> = (0..20).map(lead).collect();
        let levels = [0.05, 0.5, 0.95];
        let f = HoltWinters::new()
            .forecast(&ForecastRequest {
                levels: &levels,
                ..ForecastRequest::new(&context, 2)
            })
            .unwrap();
        assert_eq!(f.levels, levels);
        assert_eq!(f.quantiles[0].len(), 3);
        assert_eq!(
            HoltWinters::new().forecast(&ForecastRequest::new(&context, 0)),
            Err(ForecastError::ZeroHorizon)
        );
    }

    #[test]
    fn no_season_in_noise_free_trend_or_constant() {
        let trend: Vec<f64> = (0..60).map(lead).collect();
        assert_eq!(detect_period(&trend), None);
        assert_eq!(detect_period(&[2.0; 60]), None);
        assert_eq!(detect_period(&[1.0, 2.0, 3.0]), None);
    }
}
