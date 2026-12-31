// The parts of a whole, such as the slices of a ring: a colour for each, and a
// legend that says the share of each, so that no slice needs its colour.

import type { chartTokens } from '#lib/echarts.js';
import type { LegendItem } from '#lib/legend.js';

type SliceTokens = Pick<ReturnType<typeof chartTokens>, 'series' | 'extraSeries' | 'text'>;

/** The fifth colour of a series is a blue next to the first one. */
const SECOND_BLUE = 4;

/** Eight colours for slices that touch. No two of them are a blue or a pink. */
export const sliceColors = ({ series, extraSeries: [violet], text }: SliceTokens): string[] => [
    ...series.filter((_, i) => i !== SECOND_BLUE),
    violet,
    text,
];

export interface Slice {
    name: string;
    value: number;
}

function shareText(value: number, total: number): string {
    const percent = (100 * value) / total;
    return percent > 0 && percent < 1 ? 'under 1 %' : `${Math.round(percent)} %`;
}

/** The legend of `slices`, in their order: each colour, name, count and share. */
export function shareLegend(slices: readonly Slice[], t: SliceTokens): LegendItem[] {
    const total = slices.reduce((sum, { value }) => sum + value, 0);
    const colors = sliceColors(t);
    return slices.map(({ name, value }, i) => ({
        label: `${name}: ${value} (${shareText(value, total)})`,
        color: colors[i % colors.length],
    }));
}
