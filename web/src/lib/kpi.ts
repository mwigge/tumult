// How the change of a key number of the Overview reads. A rise is good for
// one number and bad for another, so a word says which.

import { BAND } from './chart-theme';

/** Whether more of a number is good. A number that is not here is neither. */
const MORE_IS_GOOD: Readonly<Record<string, boolean>> = {
    pass_rate: true,
    coverage: true,
    deviation_rate: false,
    mttr_s: false,
};

export interface ChangeLook {
    /** Up or down, or nothing for no change. */
    sign: string;
    word: string;
    /** The colour of the sign; none for a change that is neither good nor bad. */
    color: string | null;
}

/** How a change `way` of the number `name` looks. */
export function changeLook(name: string, way: 'up' | 'down' | 'flat'): ChangeLook {
    if (way === 'flat') return { sign: '', word: 'no change', color: null };
    const sign = way === 'up' ? '▲' : '▼';
    if (!Object.hasOwn(MORE_IS_GOOD, name)) return { sign, word: '', color: null };
    const better = MORE_IS_GOOD[name] === (way === 'up');
    return better
        ? { sign, word: 'better', color: BAND.good }
        : { sign, word: 'worse', color: BAND.poor };
}
