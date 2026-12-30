// How a state looks in the cell of a table: a word, a sign of its own shape
// and a colour. The word and the sign say it all, so the colour only helps.
// `StateMark` draws it.

export interface StateLook {
    word: string;
    sign: string;
    /** An Okabe-Ito colour, 3:1 or more on the panel. */
    color: string;
    /** Whether the sign stands on a fill of the colour, or in the colour in an empty box. */
    filled: boolean;
}
