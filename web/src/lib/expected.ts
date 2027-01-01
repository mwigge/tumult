// The panel of the page Alerts about the next seven days: what it says when
// no service is expected to pass its limit, and how sure a forecast is.

import { ODD_GUIDE_URL } from './odd';
import type { ExpectedLimits } from './types';

/** How Tumult forecasts, and how often it is right. */
export const SURE_GUIDE_URL = `${ODD_GUIDE_URL}#how-sure-a-warning-is`;

/** What Tumult needs for a forecast and a limit. */
const NEEDED_GUIDE_URL = `${ODD_GUIDE_URL}#turn-it-on`;

const NOT_ALL_IS_WELL = 'No warning does not mean that all is well.';

/** How sure a forecast is. `a_steady_series_is_rarely_said_to_reach_a_limit_and_a_growing_one_is`
    of the daemon counts it. */
export const HOW_SURE = `On made-up numbers, Tumult saw 206 of 300 services that got slower, and warned wrongly about none of 300 steady ones. Nobody has measured it on real numbers yet. ${NOT_ALL_IS_WELL}`;

/** Which filters of the page count. */
export const WHICH_FILTERS =
    'The filters for service and environment count here too. State, source and time do not: they are about alerts that came.';

interface Quiet {
    text: string;
    link: { href: string; label: string };
}

const services = (count: number): string => `${count} service${count === 1 ? '' : 's'}`;

/** What the page says when no service is expected to pass its limit, and where
    to read on. `filtered`: for one service or environment only. */
export function quietText(answer: ExpectedLimits, filtered: boolean): Quiet {
    const needed = { href: NEEDED_GUIDE_URL, label: 'What is needed' };
    if (answer.with_limit > 0) {
        return {
            text: `No service is expected to pass its limit in the next 7 days. Tumult looked at ${services(answer.with_limit)} with a limit. ${NOT_ALL_IS_WELL}`,
            link: { href: SURE_GUIDE_URL, label: 'How sure this is' },
        };
    }
    const none = 'No forecast of the next 7 days:';
    if (answer.without_limit > 0) {
        return { text: `${none} no service has a limit for its slowest answers.`, link: needed };
    }
    if (answer.has_hours) {
        return {
            text: `${none} Tumult needs three weeks of answer times, up to yesterday.`,
            link: needed,
        };
    }
    if (filtered) {
        return {
            text: `${none} no tool sends hourly numbers for this service or environment.`,
            link: needed,
        };
    }
    return { text: `${none} no connected tool sends hourly numbers yet.`, link: needed };
}

/** How many services are past their limit now, or `null` when none is. */
export function pastText({ past }: ExpectedLimits): string | null {
    if (past === 0) return null;
    return `${services(past)} ${past === 1 ? 'is past its' : 'are past their'} limit already.`;
}
