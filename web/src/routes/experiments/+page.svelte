<script lang="ts">
    import { page } from '$app/state';
    import { goto } from '$app/navigation';
    import { onMount } from 'svelte';
    import { api, fmtAgo, fmtDuration, shortId } from '#lib/api.js';
    import { experimentDurationNs } from '#lib/duration.js';
    import { recordHref, reviewLabel } from '#lib/manual.js';
    import type { Dimensions, ExperimentRow } from '#lib/types.js';
    import Badge from '#lib/components/Badge.svelte';
    import StatusBadge from '#lib/components/StatusBadge.svelte';
    import RangeSwitch from '#lib/components/RangeSwitch.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';
    import { onRow } from '#lib/rows.js';

    // The runs of an SLO are of any age until a range is chosen: the page
    // of the SLO lists its tests, however old.
    const filters = $derived({
        range:
            page.url.searchParams.get('range') ?? (page.url.searchParams.has('slo') ? '' : '24h'),
        outcome: page.url.searchParams.get('outcome') ?? '',
        target: page.url.searchParams.get('target') ?? '',
        fault: page.url.searchParams.get('fault') ?? '',
        origin: page.url.searchParams.get('origin') ?? '',
        q: page.url.searchParams.get('q') ?? '',
        // The runs that named this SLO, from "Test this SLI" on its page.
        slo: page.url.searchParams.get('slo') ?? '',
    });

    let dims: Dimensions | null = $state(null);
    let rows: ExperimentRow[] | null = $state(null);
    let error: string | null = $state(null);

    onMount(() => {
        api.dimensions()
            .then((d) => (dims = d))
            .catch(() => {});
    });

    $effect(() => {
        // Touch every filter so the effect re-runs on any change; debounce for
        // the free-text search.
        const params = { ...filters };
        let cancelled = false;
        rows = null;
        error = null;
        const t = setTimeout(() => {
            api.experiments(params)
                .then((r) => !cancelled && (rows = r.experiments))
                .catch((e) => !cancelled && (error = String(e)));
        }, 200);
        return () => {
            cancelled = true;
            clearTimeout(t);
        };
    });

    function setFilter(key: string, value: string) {
        // eslint-disable-next-line svelte/prefer-svelte-reactivity -- Local calculation; no retained reactive state.
        const params = new URLSearchParams(page.url.searchParams.toString());
        if (value) params.set(key, value);
        else params.delete(key);
        goto(`?${params}`, { replace: true, reset: false });
    }
</script>

<PageHeader
    title="Experiments"
    sub={rows ? `${rows.length} run${rows.length === 1 ? '' : 's'}` : 'newest first'}
>
    <div class="controls">
        {#if filters.slo}
            <button
                type="button"
                class="chip"
                data-testid="slo-filter"
                aria-label="SLO {filters.slo}: show the runs of every SLO"
                title="Show the runs of every SLO"
                onclick={() => setFilter('slo', '')}
            >
                SLO {filters.slo} <span class="x">×</span>
            </button>
        {/if}
        <input
            type="search"
            aria-label="Search name or id"
            placeholder="search name or id…"
            value={filters.q}
            oninput={(e) => setFilter('q', e.currentTarget.value)}
        />
        <select
            aria-label="Outcome"
            value={filters.outcome}
            onchange={(e) => setFilter('outcome', e.currentTarget.value)}
        >
            <option value="">all outcomes</option>
            {#each dims?.outcomes ?? [] as o (o)}
                <option value={o.toLowerCase()}>{o}</option>
            {/each}
            <option value="incomplete">incomplete</option>
        </select>
        <select
            aria-label="Fault"
            value={filters.fault}
            onchange={(e) => setFilter('fault', e.currentTarget.value)}
        >
            <option value="">all faults</option>
            {#each dims?.faults ?? [] as f (f)}
                <option value={f}>{f}</option>
            {/each}
        </select>
        <select
            aria-label="Target"
            value={filters.target}
            onchange={(e) => setFilter('target', e.currentTarget.value)}
        >
            <option value="">all targets</option>
            {#each dims?.targets ?? [] as t (t)}
                <option value={t}>{t}</option>
            {/each}
        </select>
        <select
            aria-label="Origin"
            value={filters.origin}
            onchange={(e) => setFilter('origin', e.currentTarget.value)}
        >
            <option value="">all origins</option>
            <option value="automated">automated</option>
            <option value="manual">manual</option>
        </select>
        <RangeSwitch value={filters.range} onchange={(r) => setFilter('range', r)} />
    </div>
</PageHeader>

<Panel scroll>
    {#if error}
        <State kind="error">Failed to load experiments: {error}</State>
    {:else if !rows}
        <State kind="loading" height={240} />
    {:else if rows.length === 0}
        <State kind="empty">No experiments match these filters.</State>
    {:else}
        <table class="data">
            <thead>
                <tr>
                    <th>Status</th><th>Experiment</th><th>ID</th><th>Started</th>
                    <th>Duration</th><th>Faults</th><th>Target</th>
                </tr>
            </thead>
            <tbody>
                {#each rows as row (row.id)}
                    {#if row.origin === 'manual'}
                        <!-- Manual records have no span waterfall; they open on the Manual page. -->
                        <tr class="clickable" onclick={onRow(() => goto(recordHref(row.id)))}>
                            <td><StatusBadge status={row.status} /></td>
                            <td>
                                <a class="row-link" href={recordHref(row.id)}>{row.name ?? '—'}</a>
                                <Badge
                                    kind="review"
                                    value={row.review_status}
                                    class="origin"
                                    title="review status: {row.review_status ?? 'unknown'}"
                                    label={reviewLabel(row.review_status)}
                                />
                            </td>
                            <td class="mono" style="color: var(--text-dim)">{shortId(row.id)}</td>
                            <td title={new Date(row.started_ns / 1e6).toISOString()}>
                                {fmtAgo(row.started_ns)}
                            </td>
                            <td class="mono">{fmtDuration(experimentDurationNs(row))}</td>
                            <td class="mono" style="color: var(--warn)">{row.faults ?? ''}</td>
                            <td class="mono">{row.target_system ?? '—'}</td>
                        </tr>
                    {:else}
                        <tr class="clickable" onclick={onRow(() => goto(`/experiments/${row.id}`))}>
                            <td><StatusBadge status={row.status} /></td>
                            <td>
                                <a class="row-link" href="/experiments/{row.id}">
                                    {row.name ?? '—'}
                                </a>
                                {#if row.journal_only}
                                    <Badge
                                        tone="neutral"
                                        class="origin"
                                        title="This run sent no trace. The lake holds its journal."
                                        label="journal only"
                                    />
                                {/if}
                            </td>
                            <td class="mono" style="color: var(--text-dim)">{shortId(row.id)}</td>
                            <td title={new Date(row.started_ns / 1e6).toISOString()}>
                                {fmtAgo(row.started_ns)}
                            </td>
                            <td class="mono">{fmtDuration(experimentDurationNs(row))}</td>
                            <td class="mono" style="color: var(--warn)">{row.faults ?? ''}</td>
                            <td class="mono">{row.target_system ?? '—'}</td>
                        </tr>
                    {/if}
                {/each}
            </tbody>
        </table>
    {/if}
</Panel>

<style>
    .controls {
        margin-left: auto;
        display: flex;
        gap: var(--space-2);
        flex-wrap: wrap;
    }
</style>
