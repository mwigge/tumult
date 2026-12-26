<script lang="ts">
    import { api } from '#lib/api.js';
    import type { ValidateToonResponse } from '#lib/types.js';
    import PlanNotes from './PlanNotes.svelte';
    import PlanRefusals from './PlanRefusals.svelte';
    import State from './State.svelte';

    let {
        toon = $bindable(),
        result = $bindable(),
        file = false,
    }: {
        toon: string;
        result: ValidateToonResponse | null;
        /** Offer to open a file of the reader. */
        file?: boolean;
    } = $props();

    let validating = $state(false);
    let validateError = $state<string | null>(null);

    // Editing the TOON invalidates the last validation — the banner follows
    // the text, not the other way round.
    function edited(text: string) {
        toon = text;
        result = null;
        validateError = null;
    }

    async function open(input: HTMLInputElement) {
        const chosen = input.files?.[0];
        if (!chosen) return;
        try {
            edited(await chosen.text());
        } catch (e) {
            validateError = `The file ${chosen.name} could not be read. Choose it again, or paste its text. ${String(e)}`;
        }
        // The same file, changed on the disk, can be chosen again.
        input.value = '';
    }

    async function validate() {
        if (validating || toon.trim() === '') return;
        validating = true;
        validateError = null;
        try {
            result = await api.validateToon(toon);
        } catch (e) {
            // Registration needs the operator role; a 403 lands here and is shown
            // as-is — the API is the gate, the UI stays out of the way.
            result = null;
            validateError = String(e);
        } finally {
            validating = false;
        }
    }
</script>

{#if file}
    <label class="file">
        Open a file
        <input type="file" accept=".toon,.txt,text/plain" onchange={(e) => open(e.currentTarget)} />
    </label>
{/if}
<textarea
    class="toon"
    aria-label="Experiment TOON"
    spellcheck="false"
    placeholder={file ? 'Or paste the text of your experiment here' : undefined}
    value={toon}
    oninput={(e) => edited(e.currentTarget.value)}></textarea>

<div class="actions">
    <button class="primary" onclick={validate} disabled={validating || toon.trim() === ''}>
        {validating ? 'Validating…' : 'Validate & register'}
    </button>
    <span class="hint">
        This checks the experiment and saves it. It starts nothing. You need the role operator.
    </span>
</div>

{#if validateError}
    <State kind="error">{validateError}</State>
{:else if result && !result.valid && result.refusals?.length}
    <PlanRefusals
        title="The file is not saved yet. This stops it:"
        refusals={result.refusals.map((refusal) => ({ ...refusal, stops: 'run' as const }))}
    />
{:else if result && !result.valid}
    <State kind="error">The file is not saved yet: {result.error}</State>
{:else if result && result.valid}
    <div class="ok">
        Valid — registered as <span class="mono">{result.registry_id}</span>{result.registered
            ? ''
            : ' (identical TOON was already registered)'}.
    </div>
    <PlanNotes warnings={result.warnings} />
{/if}

<style>
    .file {
        display: block;
        margin-bottom: var(--space-3);
    }
    .toon {
        width: 100%;
        min-height: 22rem;
        font-family: var(--mono);
        font-size: var(--font-size-xs);
        line-height: var(--line-height-body);
        white-space: pre;
    }
    .actions {
        display: flex;
        align-items: center;
        gap: var(--space-3);
        margin: var(--space-3) 0;
    }
    .hint {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        margin-top: 0;
    }
    .ok {
        color: var(--ok);
        font-size: var(--font-size-md);
        margin-bottom: var(--space-2);
    }
</style>
