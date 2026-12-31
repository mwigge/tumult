// A reading of telemetry covers a step of time, from ten seconds to hours, and
// has the time at which the step begins. A line from reading to reading begins
// to climb a whole step too early. Here each reading is level over its step.

export type Point = [number, number | null];

/**
 * The points of a line with `step: 'end'`, which holds a value until the next
 * point. The last reading before a gap gets a point at the end of its step, or
 * it would have no length.
 */
export function held(ts: number[], values: (number | null)[], stepMs: number): Point[] {
    return ts.flatMap((at, i): Point[] => {
        const value = values[i] ?? null;
        const isLast = value !== null && (values[i + 1] ?? null) === null;
        return isLast
            ? [
                  [at, value],
                  [at + stepMs, value],
              ]
            : [[at, value]];
    });
}

/** The index of the step that covers `at`, or -1 before the first one. */
export const stepAt = (ts: number[], at: number): number => ts.findLastIndex((from) => from <= at);
