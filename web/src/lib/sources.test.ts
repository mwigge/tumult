import { describe, expect, it } from 'vitest';

import { predictions, sourceWords } from './sources';

describe('where a number comes from', () => {
    it('is measured, or predicted by the model that answered', () => {
        expect(sourceWords(null)).toBe('measured');
        expect(sourceWords('timestral')).toBe('predicted by Timestral');
        expect(sourceWords('holt-winters')).toBe('predicted by the built-in model');
    });
});

describe('what each model predicted in a chart', () => {
    it('is one heading when one model made it all', () => {
        expect(predictions('timestral', ['timestral', 'timestral'])).toEqual([
            'Predicted by Timestral',
        ]);
        expect(predictions(null, ['holt-winters'])).toEqual(['Predicted by the built-in model']);
        expect(predictions(null, [])).toEqual([]);
    });

    it('says what each one made when there are two', () => {
        expect(predictions('timestral', ['holt-winters'])).toEqual([
            'Predicted by Timestral: the forecast',
            'Predicted by the built-in model: the band of 1 test',
        ]);
        expect(predictions('holt-winters', ['timestral', 'holt-winters', 'timestral'])).toEqual([
            'Predicted by the built-in model: the forecast and the band of 1 test',
            'Predicted by Timestral: the bands of 2 tests',
        ]);
    });
});
