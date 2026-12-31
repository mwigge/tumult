// Where a number comes from: Tumult measured it, or a model predicted it. A
// prediction names the model that made it. `null` stands for measured.

const BUILT_IN = 'holt-winters';

/** The model as a person knows it. Any other than the built-in one is of the forecast service. */
export const modelName = (model: string): string =>
    model === BUILT_IN ? 'the built-in model' : 'Timestral';

export const sourceWords = (model: string | null): string =>
    model === null ? 'measured' : `predicted by ${modelName(model)}`;

/**
 * The headings of what is predicted in a chart: one for each model. When there
 * are two, each says what it made: the forecast, or the bands of past tests.
 * `tests` has the model of each band.
 */
export function predictions(forecast: string | null, tests: readonly string[]): string[] {
    const names = [...(forecast === null ? [] : [forecast]), ...tests].map(modelName);
    const models = [...new Set(names)];
    return models.map((name) => {
        if (models.length === 1) return `Predicted by ${name}`;
        const count = tests.filter((model) => modelName(model) === name).length;
        const made = [
            ...(forecast !== null && modelName(forecast) === name ? ['the forecast'] : []),
            ...(count === 0
                ? []
                : [count === 1 ? 'the band of 1 test' : `the bands of ${count} tests`]),
        ];
        return `Predicted by ${name}: ${made.join(' and ')}`;
    });
}
