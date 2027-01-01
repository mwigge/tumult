// The panel of odd behaviour on the page Metrics: how an odd time, a
// forecast and a series with too little history read. Plain words come first,
// then the numbers. A name comes from another tool and stays text.

import type { OddBehaviour, OddHours, OutsideSeries, SeriesAhead } from './types';

/** The guide to this panel. */
export const ODD_GUIDE_URL = 'https://tumult.rs/guides/odd-behaviour.html';

const HOURS_OF_A_DAY = 24;

/** `value` with three digits that count. */
const short = (value: number): string => `${Number(value.toPrecision(3))}`;

/** A value of `series` in the unit a person uses. */
export function seriesValue(series: string, value: number): string {
    if (series.endsWith('_ns')) {
        const ms = value / 1e6;
        if (ms >= 1000) return `${short(ms / 1000)} s`;
        return `${ms >= 10 ? Math.round(ms) : Math.round(ms * 10) / 10} ms`;
    }
    if (series.endsWith('_per_s')) return `${short(value)} a second`;
    if (series.endsWith('_share')) return `${short(value * 100)} %`;
    return short(value);
}

/** SigNoz and Grafana count spans, and Dynatrace counts requests. */
const isTraffic = (series: string): boolean =>
    series === 'spans_per_s' || series === 'requests_per_s';

/** What `series` measures, as the name of a row. */
export function seriesName(series: string): string {
    if (series === 'p99_ns') return 'slowest answers';
    if (isTraffic(series)) return 'traffic';
    return series;
}

/** What a service did, in plain words. */
export function oddTitle(odd: OddHours): string {
    const above = odd.direction === 'above';
    if (odd.series === 'p99_ns') {
        return `${odd.service} answered ${above ? 'slower' : 'faster'} than usual`;
    }
    if (isTraffic(odd.series)) {
        return `${odd.service} got ${above ? 'more' : 'less'} traffic than usual`;
    }
    return `${odd.series} of ${odd.service} was ${above ? 'higher' : 'lower'} than usual`;
}

/** The numbers an odd time was judged by. */
export function oddNumbers(odd: OddHours): string {
    const value = (of: number) => seriesValue(odd.series, of);
    const spread = Math.round(odd.spread * 100);
    return `${value(odd.value)}, where ${value(odd.usual)} was usual at this hour in the weeks before. A typical hour is about ${spread} % off.`;
}

/** A day as a person writes it. The day of a forecast is one of UTC. */
export const dayText = (ns: number): string =>
    new Date(ns / 1e6).toLocaleDateString(undefined, {
        weekday: 'short',
        month: 'short',
        day: 'numeric',
        timeZone: 'UTC',
    });

/** What the days ahead say of the limit of a service. */
export function aheadTitle(ahead: SeriesAhead): string {
    const { service, limit, reach } = ahead;
    if (!limit || !reach) return service;
    const its = `its limit of ${seriesValue(ahead.series, limit.value)}`;
    const day = reach.day_ns === null ? '' : dayText(reach.day_ns);
    switch (reach.state) {
        case 'past':
            return `${service} is past ${its}`;
        case 'expected':
            return `${service} is expected to reach ${its} around ${day}`;
        case 'possible':
            return `${service} can reach ${its} from ${day} on`;
        case 'no':
            return `${service} stays under ${its}`;
    }
}

/** The highest day ahead with its range. */
export function aheadNumbers(ahead: SeriesAhead): string {
    const top = ahead.days.reduce((a, b) => (b.expected > a.expected ? b : a));
    const value = (of: number) => seriesValue(ahead.series, of);
    return `${value(top.expected)} expected, from ${value(top.low)} to ${value(top.high)}`;
}

/** The series that a person should look at. One that can only reach its limit
    by the upper end of its range is in the table of all series. */
export const urgent = (ahead: readonly SeriesAhead[]): SeriesAhead[] =>
    ahead.filter((one) => one.reach?.state === 'past' || one.reach?.state === 'expected');

/** Whether some of the numbers are made up, as in a demo. */
export const hasMadeUp = (answer: OddBehaviour): boolean =>
    [...answer.odd, ...answer.ahead].some((row) => row.made_up);

/** What was compared, or `null` when nothing could be. */
export function comparedText(answer: OddBehaviour): string | null {
    const { series, hours, hours_not_judged: left, silent } = answer.compared;
    if (series === 0) return null;
    const calm = answer.odd_total === 0 ? 'Nothing odd in the last 7 days. ' : '';
    const gaps = left === 0 ? '' : ` ${left} hours have too few weeks before them.`;
    const quiet = silent === 0 ? '' : ` ${silent} series sent nothing new for more than 3 hours.`;
    return `${calm}Tumult compared ${hours} hours of ${series} series.${gaps}${quiet}`;
}

/** How much history a series lacks. */
export function missingText(row: OutsideSeries & { hours_missing: number }): string {
    const days = Math.ceil(row.hours_missing / HOURS_OF_A_DAY);
    return `${row.service}, ${seriesName(row.series)}: ${days} more day${days === 1 ? '' : 's'}`;
}

/** The model that predicted what a limit says, or `null` when the last day is
    past it already: that was measured. */
export const limitModel = ({ model, reach }: SeriesAhead): string | null =>
    reach?.state === 'past' ? null : model;

/** The model that predicted what `attentionText` begins with, or `null`. */
export function attentionModel(answer: OddBehaviour): string | null {
    const [limit] = urgent(answer.ahead);
    return limit ? limitModel(limit) : null;
}

/** What needs attention, in one line: the first thing, and how many more there
    are. `null` when all is as usual. */
export function attentionText(answer: OddBehaviour): string | null {
    const limits = urgent(answer.ahead);
    const count = limits.length + answer.odd_total;
    const [limit] = limits;
    const [odd] = answer.odd;
    const first = limit ? aheadTitle(limit) : odd ? oddTitle(odd) : null;
    if (first === null) return null;
    const rest = count > 1 ? `, and ${count - 1} more` : '';
    const madeUp = [...limits, ...answer.odd].every((row) => row.made_up);
    return `${first}${rest}.${madeUp ? ' These numbers are made up for this demo.' : ''}`;
}
