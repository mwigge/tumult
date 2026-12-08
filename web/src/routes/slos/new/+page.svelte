<script lang="ts">
    // A new SLO, step by step: start from an SLI the telemetry proposes or
    // from a blank SLO, say what the SLI counts, pick a target and a window,
    // add the alerts and the DORA function, then check the file and save it
    // as a draft. The API checks every rule; the page saves only a file the
    // check passed as it stands now.
    import { goto } from '$app/navigation';
    import { onMount } from 'svelte';
    import { api } from '#lib/api.js';
    import {
        ALERT_PRESETS,
        blankDraft,
        budgetTime,
        draftOf,
        maySave,
        percent,
        specOf,
    } from '#lib/slos.js';
    import type { SloDraft } from '#lib/slos.js';
    import type { MeResponse, ProposedSli } from '#lib/types.js';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import Segmented from '#lib/components/Segmented.svelte';
    import State from '#lib/components/State.svelte';

    const STARTS = [
        { value: 'proposal', label: 'A proposal' },
        { value: 'blank', label: 'A blank SLO' },
    ] as const;
    const RANGES = ['7d', '14d', '30d'];
    const NOTES: Record<ProposedSli['notes'][number], string> = {
        few_days: 'fewer than 7 days',
        few_events: 'fewer than 1,000 events',
    };

    let me = $state<MeResponse | null>(null);
    let start = $state<'proposal' | 'blank'>('proposal');
    let service = $state('');
    let range = $state('7d');
    let proposals = $state<ProposedSli[] | null>(null);
    let proposing = $state(false);
    let proposeError = $state<string | null>(null);
    let picked = $state<string | null>(null);

    let draft = $state<SloDraft>(blankDraft());
    let checked = $state<{ spec: string; yaml: string } | null>(null);
    let checkError = $state<string | null>(null);
    let checking = $state(false);
    let saving = $state(false);
    let saveError = $state<string | null>(null);

    const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));
    const spec = $derived(specOf(draft));
    const ready = $derived(checked !== null && checked.spec === JSON.stringify(spec));
    const target = $derived(Number(draft.targetPercent) / 100);

    onMount(() => {
        api.me()
            .then((answer) => (me = answer))
            .catch(() => (me = null));
    });

    async function propose() {
        proposing = true;
        proposeError = null;
        try {
            proposals = (await api.suggestSlis(service.trim(), range)).slis;
        } catch (e) {
            proposals = null;
            proposeError = reason(e);
        } finally {
            proposing = false;
        }
    }

    function use(proposal: ProposedSli) {
        draft = draftOf(proposal.slo);
        picked = proposal.slo.id;
        checked = null;
    }

    function chooseStart(next: 'proposal' | 'blank') {
        start = next;
        if (next === 'blank') {
            draft = blankDraft();
            picked = null;
            checked = null;
        }
    }

    async function check() {
        checking = true;
        checkError = null;
        const asked = JSON.stringify(spec);
        try {
            const answer = await api.checkSlo(spec);
            checked = { spec: asked, yaml: answer.yaml };
        } catch (e) {
            checked = null;
            checkError = reason(e);
        } finally {
            checking = false;
        }
    }

    async function save() {
        saving = true;
        saveError = null;
        try {
            const saved = await api.saveSlo(spec);
            await goto(`/slos/${encodeURIComponent(saved.id)}`);
        } catch (e) {
            saveError = reason(e);
        } finally {
            saving = false;
        }
    }
</script>

<PageHeader
    title="New SLO"
    back={{ href: '/slos', label: 'SLOs' }}
    sub="Pick what users feel, count it as good events of valid events, set a target you meet today"
/>

<div class="steps">
    <Panel title="1 · Start from">
        <Segmented label="start from" options={STARTS} value={start} onchange={chooseStart} />
        {#if start === 'proposal'}
            <p class="hint">
                Tumult reads the entry spans or the request histogram of each service and proposes
                SLIs, each with a target the service met on most days.
            </p>
            <div class="row">
                <label>
                    <span class="label-caps">Service <i>(optional)</i></span>
                    <input type="text" placeholder="every service" bind:value={service} />
                </label>
                <label>
                    <span class="label-caps">Telemetry of the last</span>
                    <select bind:value={range}>
                        {#each RANGES as choice (choice)}<option value={choice}>{choice}</option
                            >{/each}
                    </select>
                </label>
                <button class="btn" onclick={propose} disabled={proposing}>
                    {proposing ? 'Reading the telemetry…' : 'Propose SLIs'}
                </button>
            </div>
            {#if proposeError}
                <State kind="error">Failed to propose SLIs: {proposeError}</State>
            {:else if proposals && proposals.length === 0}
                <State kind="empty">
                    No SLI to propose: no entry span in this window. Start from a blank SLO.
                </State>
            {:else if proposals}
                <div class="scroll" data-scroll>
                    <table class="data">
                        <caption class="sr-only">The SLIs the telemetry proposes</caption>
                        <thead>
                            <tr>
                                <th scope="col">Operation</th>
                                <th scope="col">SLI</th>
                                <th scope="col">Events</th>
                                <th scope="col">Proposed target</th>
                                <th scope="col"><span class="sr-only">Use</span></th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each proposals as proposal (proposal.slo.id)}
                                <tr class:picked={picked === proposal.slo.id}>
                                    <th scope="row">
                                        {proposal.operation}
                                        <span class="line dim">
                                            {proposal.service}{proposal.environment
                                                ? ` · ${proposal.environment}`
                                                : ''}
                                        </span>
                                    </th>
                                    <td>
                                        {proposal.kind}{proposal.threshold_ms === null
                                            ? ''
                                            : `, at most ${proposal.threshold_ms} ms`}
                                    </td>
                                    <td class="mono">
                                        {proposal.good_events} of {proposal.valid_events}
                                        <span class="line dim">
                                            {proposal.days} days{#each proposal.notes as note (note)},
                                                {NOTES[note]}{/each}
                                        </span>
                                    </td>
                                    <td class="mono">{percent(proposal.target)}</td>
                                    <td>
                                        <button
                                            class="btn"
                                            aria-label="Use {proposal.slo.id}"
                                            onclick={() => use(proposal)}>Use</button
                                        >
                                    </td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                </div>
            {/if}
        {/if}
    </Panel>

    <Panel title="2 · SLI">
        <p class="hint">
            The SLI is a share: the good events over the valid events of the entry operations of the
            service.
        </p>
        <div class="grid cols-2">
            <label>
                <span class="label-caps">Service <b class="req">*</b></span>
                <input type="text" placeholder="service.name" bind:value={draft.service} />
            </label>
            <label>
                <span class="label-caps">Environment <i>(optional)</i></span>
                <input type="text" placeholder="every environment" bind:value={draft.environment} />
            </label>
            <label>
                <span class="label-caps">Kind</span>
                <select bind:value={draft.kind}>
                    <option value="availability">availability: the event did not fail</option>
                    <option value="latency">latency: the event was fast enough</option>
                </select>
            </label>
            <label>
                <span class="label-caps">Events from</span>
                <select bind:value={draft.source}>
                    <option value="spans">entry spans</option>
                    <option value="metric">a request histogram</option>
                </select>
            </label>
            {#if draft.source === 'metric'}
                <label>
                    <span class="label-caps">Histogram <b class="req">*</b></span>
                    <input
                        type="text"
                        placeholder="http.server.request.duration"
                        bind:value={draft.metric}
                    />
                </label>
            {/if}
            {#if draft.kind === 'availability'}
                <label>
                    <span class="label-caps">Good below status</span>
                    <input type="text" inputmode="numeric" bind:value={draft.statusBelow} />
                </label>
            {:else}
                <label>
                    <span class="label-caps">Good at most, in ms <b class="req">*</b></span>
                    <input type="text" inputmode="numeric" bind:value={draft.thresholdMs} />
                </label>
            {/if}
            <label class="wide">
                <span class="label-caps">Operations <i>(one on each line; none means all)</i></span>
                <textarea rows="3" placeholder="GET /orders" bind:value={draft.operations}
                ></textarea>
            </label>
        </div>
    </Panel>

    <Panel title="3 · Target and window">
        <div class="grid cols-2">
            <label>
                <span class="label-caps">Target, in % <b class="req">*</b></span>
                <input type="text" inputmode="decimal" bind:value={draft.targetPercent} />
            </label>
            <label>
                <span class="label-caps">Window, in days <b class="req">*</b></span>
                <input type="text" inputmode="numeric" bind:value={draft.windowDays} />
            </label>
        </div>
        <p class="hint" data-testid="slo-budget">
            Error budget: {budgetTime(target, Number(draft.windowDays))} of {draft.windowDays} days. Pick
            a target the service meets today; one outage of 2 hours spends all of a 99.7 % budget over
            28 days.
        </p>
    </Panel>

    <Panel title="4 · Alerts and DORA">
        <div class="grid cols-2">
            <label>
                <span class="label-caps">Criticality</span>
                <select bind:value={draft.criticality}>
                    <option value="blocking">blocking</option>
                    <option value="major">major</option>
                    <option value="minor">minor</option>
                </select>
            </label>
            <label>
                <span class="label-caps">Function <i>(optional ict.entity.id)</i></span>
                <input type="text" placeholder="cif-0042" bind:value={draft.fn} />
            </label>
            <label class="wide">
                <span class="label-caps">User journey <i>(optional)</i></span>
                <input type="text" placeholder="place an order" bind:value={draft.journey} />
            </label>
        </div>
        <label class="check">
            <input type="checkbox" bind:checked={draft.page} />
            Page: {ALERT_PRESETS.page.burn_rate}× burn over {ALERT_PRESETS.page.long} and {ALERT_PRESETS
                .page.short}, 2 % of the budget in an hour.
        </label>
        <label class="check">
            <input type="checkbox" bind:checked={draft.ticket} />
            Ticket: {ALERT_PRESETS.ticket.burn_rate}× burn over {ALERT_PRESETS.ticket.long} and {ALERT_PRESETS
                .ticket.short}, 10 % of the budget in three days.
        </label>
        <p class="hint">
            The alerts are the alert thresholds of DORA Art. 10(2) and the early warnings of Art.
            17(3)(a). An active SLO that names a function counts for its rows.
        </p>
    </Panel>

    <Panel title="5 · Name and review">
        <div class="grid cols-2">
            <label>
                <span class="label-caps">Id <b class="req">*</b></span>
                <input type="text" placeholder="orders-availability" bind:value={draft.id} />
            </label>
            <label>
                <span class="label-caps">Name <b class="req">*</b></span>
                <input type="text" placeholder="Orders answer" bind:value={draft.name} />
            </label>
        </div>
        <div class="row">
            <button class="btn" onclick={check} disabled={checking}>
                {checking ? 'Checking…' : 'Check the SLO'}
            </button>
            <button
                class="btn primary"
                onclick={save}
                disabled={!ready || saving || !maySave(me)}
                title={maySave(me) ? undefined : 'An operator saves an SLO'}
            >
                {saving ? 'Saving…' : 'Save as draft'}
            </button>
        </div>
        {#if checkError}
            <State kind="error">The SLO breaks a rule: {checkError}</State>
        {:else if checked && !ready}
            <p class="hint">The fields changed since the check: check the SLO again.</p>
        {/if}
        {#if saveError}
            <State kind="error">The SLO was not saved: {saveError}</State>
        {/if}
        {#if checked}
            <pre class="mono file" data-testid="slo-file">{checked.yaml}</pre>
        {/if}
    </Panel>
</div>

<style>
    /* One column no wider than the page: a wide table scrolls in its panel. */
    .steps {
        display: grid;
        grid-template-columns: minmax(0, 1fr);
        gap: var(--space-4);
    }
    .hint {
        margin: var(--space-2) 0;
    }
    .row {
        display: flex;
        flex-wrap: wrap;
        align-items: flex-end;
        gap: var(--space-3);
        margin: var(--space-3) 0;
    }
    .wide {
        grid-column: 1 / -1;
    }
    .check {
        display: block;
        margin-top: var(--space-2);
    }
    .line {
        display: block;
    }
    /* The box of the hidden names too, so they scroll with the table. */
    .scroll {
        position: relative;
        overflow-x: auto;
    }
    tr.picked {
        background: var(--bg-hover);
    }
    .file {
        margin: var(--space-3) 0 0;
        white-space: pre-wrap;
        font-size: var(--font-size-xs);
    }
</style>
