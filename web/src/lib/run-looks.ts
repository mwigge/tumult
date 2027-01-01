// What the panel "What this test looked at" says of a run: where its checks
// stood, what else the lake recorded of the target, and what was faulted.
import { layerWord, PLACE_STATES } from './layer';
import type { StateLook } from './state-look';
import type { LayerGap, RunFault, RunLook, RunLooks, RunSignals } from './types';

const { checked: CHECKED, recorded: RECORDED, gap: GAP, none: NONE } = PLACE_STATES;
const { not_said: NOT_SAID, not_recorded: NOT_RECORDED } = PLACE_STATES;

/** The states a row can have, for the legend. */
export const LOOK_STATES = [
    { look: CHECKED, means: 'a check of the test read it, so it could fail the test.' },
    { look: RECORDED, means: 'Tumult has it from the time of the run, and no check read it.' },
    { look: GAP, means: 'something to do, see below the table.' },
];

type Place = 'black' | 'grey' | 'white';

/** The place each gap is about, as in the table on Resilience. */
const GAP_AT: Record<LayerGap['rule'], Place> = {
    never_from_outside: 'black',
    nothing_says_why: 'grey',
};

export interface LookRow {
    place: string;
    look: StateLook;
    what: string;
}

const counted = (n: number, one: string, many = `${one}s`) =>
    n === 0 ? [] : [`${n.toLocaleString('en')} ${n === 1 ? one : many}`];

/** The signals of the target that belong to `place`. Nothing recorded is
    seen from outside. */
function recorded(place: Place, signals: RunSignals | null): string {
    if (!signals || place === 'black') return '';
    if (place === 'white') return counted(signals.spans, 'span').join('');
    return [...counted(signals.metrics, 'metric point'), ...counted(signals.logs, 'log line')].join(
        ' and ',
    );
}

/** Why nothing is there, with the name that was looked for. */
function nothing(place: Place, signals: RunSignals | null): string {
    if (place === 'black') return 'no check used the service as a user does';
    if (!signals) return 'the test names no target, so Tumult can not find its signals';
    const what = place === 'grey' ? 'metrics or logs' : 'traces';
    const where = signals.environment ? ` in ${signals.environment}` : '';
    return `no ${what} of "${signals.target}"${where} in the time of the run`;
}

const named = ({ step, by }: RunLook) => (by === 'step' ? `${step} (as the test says)` : step);

function row(place: Place, looks: RunLooks, journal: boolean): LookRow {
    const { checks, load, signals, gaps } = looks;
    const read = (checks ?? []).filter(({ layer }) => layer === place).map(named);
    if (load && place === 'black') read.push('load test');
    const seen = recorded(place, signals);
    const at = (look: StateLook, what: string): LookRow => ({
        place: layerWord(place),
        look,
        what,
    });
    if (read.length > 0) {
        return at(CHECKED, read.join(' · ') + (seen && `. Also recorded: ${seen}`));
    }
    if (seen) return at(RECORDED, `${seen}, no check read them`);
    const gap = gaps.some(({ rule }) => GAP_AT[rule] === place) ? GAP : null;
    if (!checks) {
        return at(
            gap ?? NOT_RECORDED,
            journal ? 'this run is older than 3.2.0' : 'the lake has no journal of this run',
        );
    }
    if (checks.some(({ layer }) => !layer)) {
        return at(gap ?? NOT_SAID, 'a check does not say where it looks from, see below');
    }
    return at(gap ?? NONE, nothing(place, signals));
}

/** One row for each place. `journal` is whether the lake has the journal of the run. */
export const lookRows = (looks: RunLooks, journal: boolean): LookRow[] =>
    (['black', 'grey', 'white'] as const).map((place) => row(place, looks, journal));

/** The names of the checks that do not say where they look from. */
export const notSaid = ({ checks }: RunLooks): string[] =>
    (checks ?? []).filter(({ layer }) => !layer).map(({ step }) => step);

/** What the steps of the run acted on: each place with its faults. */
export function actsOn(faults: RunFault[]): string {
    const places = new Map<string, Set<string>>();
    for (const { step, function: name, place } of faults) {
        const at = place ?? 'not known';
        places.set(at, (places.get(at) ?? new Set()).add(name ?? step));
    }
    return [...places].map(([at, names]) => `${at} (${[...names].join(', ')})`).join(' · ');
}
