<script lang="ts">
    // Org hierarchy rollups: root = KPI cards + treemap; drill by click with
    // breadcrumb + ?node= URL state; non-root = indented tree table.
    // `?view=dora` shows DORA coverage and the maturity level instead.
    import { page } from '$app/state';
    import { goto } from '$app/navigation';
    import { onMount } from 'svelte';
    import { api } from '#lib/api.js';
    import type { EChartsCoreOption } from '#lib/echarts.js';
    import { INK_ON_FILL } from '#lib/chart-theme.js';
    import { chartTheme, chartTokens, followTheme } from '#lib/echarts.js';
    import {
        bandColor,
        bandGlyph,
        bandLabel,
        deltaClass,
        fmtDelta,
        fmtScore,
        tileLabel,
        tileScore,
    } from '#lib/org-score.js';
    import { COMPLIANCE_SCORE, COMPLIANCE_SCORE_LINE } from '#lib/score-names.js';
    import { strong, tip, tipFormatter } from '#lib/tooltip.js';
    import type { OrgNodeScore, ScoreTree, SparkPoint } from '#lib/types.js';
    import EChart from '#lib/components/EChart.svelte';
    import Sparkline from '#lib/components/Sparkline.svelte';
    import RangeSwitch from '#lib/components/RangeSwitch.svelte';
    import DoraScore from '#lib/components/DoraScore.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';
    import TabPanel from '#lib/components/TabPanel.svelte';
    import Tabs from '#lib/components/Tabs.svelte';
    import { withParam } from '#lib/tabs.js';
    import { onRow } from '#lib/rows.js';

    const VIEWS: { value: 'org' | 'dora'; label: string }[] = [
        { value: 'org', label: 'Org scores' },
        { value: 'dora', label: 'DORA and maturity' },
    ];

    const node = $derived(page.url.searchParams.get('node') ?? '');
    const range = $derived(page.url.searchParams.get('range') ?? '7d');

    const view = $derived(page.url.searchParams.get('view') === 'dora' ? 'dora' : 'org');
    const lei = $derived(page.url.searchParams.get('lei') ?? '');
    // The rows of the DORA heatmap: functions, or org units with `?by=org`.
    const by = $derived(page.url.searchParams.get('by') === 'org' ? 'org' : 'entity');

    let tree: ScoreTree | null = $state(null);
    let error: string | null = $state(null);

    function setView(next: 'org' | 'dora') {
        goto(withParam(page.url.searchParams, 'view', next === 'dora' ? 'dora' : null), {
            reset: false,
        });
    }

    function setLei(next: string) {
        // eslint-disable-next-line svelte/prefer-svelte-reactivity -- Local calculation; no retained reactive state.
        const params = new URLSearchParams(page.url.searchParams.toString());
        if (next) params.set('lei', next);
        else params.delete('lei');
        goto(`?${params}`, { replace: true, reset: false });
    }

    function setBy(next: 'entity' | 'org') {
        goto(withParam(page.url.searchParams, 'by', next === 'org' ? 'org' : null), {
            replace: true,
            reset: false,
        });
    }

    $effect(() => {
        const n = node;
        const r = range;
        if (view === 'dora') return;
        let cancelled = false;
        tree = null;
        error = null;
        api.scoreTree(n, r)
            .then((t) => !cancelled && (tree = t))
            .catch((e) => !cancelled && (error = String(e)));
        return () => {
            cancelled = true;
        };
    });

    /** The view of the node at `path`, in the range and view of the page. */
    function nodeHref(path: string): string {
        // eslint-disable-next-line svelte/prefer-svelte-reactivity -- Local calculation; no retained reactive state.
        const params = new URLSearchParams(page.url.searchParams.toString());
        if (path) params.set('node', path);
        else params.delete('node');
        return `?${params}`;
    }

    function drill(path: string) {
        goto(nodeHref(path), { reset: false });
    }

    function setRange(r: string) {
        // eslint-disable-next-line svelte/prefer-svelte-reactivity -- Local calculation; no retained reactive state.
        const params = new URLSearchParams(page.url.searchParams.toString());
        params.set('range', r);
        goto(`?${params}`, { replace: true, reset: false });
    }

    // Breadcrumb segments for the current node path.
    const crumbs = $derived(node === '' ? [] : node.split('/'));

    // The treemap is drawn in the colours of the theme in force.
    let theme = $state(chartTheme());
    onMount(() => followTheme((next) => (theme = next)));
    const tokens = $derived(chartTokens(theme));

    let treemapOption: EChartsCoreOption | null = $state(null);
    /** What a tile of the treemap carries for its tooltip. */
    interface TreeTip {
        path?: string;
        score?: number | null;
        band?: string;
        scored?: number;
        expected?: number;
    }

    $effect(() => {
        if (!tree || node !== '') {
            treemapOption = null;
            return;
        }
        const children: OrgNodeScore[] = tree.children;
        treemapOption = {
            tooltip: {
                formatter: tipFormatter((p: { data?: TreeTip }) => {
                    const d = p.data ?? {};
                    return tip(
                        strong(d.path),
                        tileScore(d.score ?? null, d.band ?? ''),
                        `coverage ${d.scored ?? 0}/${d.expected ?? 0}`,
                    );
                }),
            },
            series: [
                {
                    type: 'treemap',
                    roam: false,
                    nodeClick: false,
                    breadcrumb: { show: false },
                    width: '100%',
                    height: '100%',
                    label: {
                        show: true,
                        formatter: (p: { name?: string; data?: { score?: number | null } }) =>
                            tileLabel(p.name ?? '', p.data?.score ?? null),
                        color: INK_ON_FILL,
                        fontWeight: tokens.font.weight,
                        fontSize: tokens.font.size.md,
                    },
                    itemStyle: { borderColor: tokens.bg, borderWidth: 2, gapWidth: 3 },
                    emphasis: { label: { color: INK_ON_FILL } },
                    data: children.map((c: OrgNodeScore) => ({
                        name: c.name,
                        // Area ∝ Σ criticality weights of the subtree's leaves; a tiny
                        // floor keeps empty subtrees visible.
                        value: Math.max(c.weight, 0.2),
                        path: c.path,
                        score: c.score,
                        band: c.band,
                        scored: c.scored,
                        expected: c.expected,
                        itemStyle: { color: bandColor(c.band) },
                    })),
                },
            ],
        };
    });

    function onTreemapClick(params: { data?: unknown }) {
        const d = params.data as { path?: string } | undefined;
        if (d?.path) drill(d.path);
    }

    let sparkPoints: SparkPoint[] = $state([]);
    $effect(() => {
        const t = tree;
        sparkPoints = t ? t.sparkline.map((p: [number, number]) => ({ ts: p[0], v: p[1] })) : [];
    });
</script>

<PageHeader title="Scores">
    <Tabs
        id="scores"
        label="score view"
        class="views"
        selectedClass="on"
        options={VIEWS}
        value={view}
        onchange={setView}
    />
    {#if view === 'org'}
        <nav class="crumbs" aria-label="org breadcrumb">
            <button class={{ current: node === '' }} onclick={() => drill('')}>company</button>
            {#each crumbs as seg, i (i)}
                <span class="sep">/</span>
                <button
                    class={{ current: i === crumbs.length - 1 }}
                    onclick={() => drill(crumbs.slice(0, i + 1).join('/'))}
                >
                    {seg}
                </button>
            {/each}
        </nav>
        <div class="controls">
            <RangeSwitch value={range} onchange={setRange} />
        </div>
    {/if}
</PageHeader>

<TabPanel id="scores" value={view}>
    {#if view === 'dora'}
        <DoraScore {lei} onlei={setLei} {by} onby={setBy} />
    {:else if error}
        <Panel><State kind="error">Failed to load org scores: {error}</State></Panel>
    {:else if !tree}
        <Panel><State kind="loading" height={320} /></Panel>
    {:else}
        <div class="cards">
            <div class="panel card">
                <div class="label">Score — {tree.name}</div>
                <div class="value mono" style="color: {bandColor(tree.band)}">
                    <span class="glyph">{bandGlyph(tree.band)}</span>{fmtScore(tree.score)}
                </div>
                <div class="hint">{bandLabel(tree.band)}</div>
            </div>
            <div class="panel card">
                <div class="label">Δ vs previous {range}</div>
                <div class="value mono delta {deltaClass(tree.delta)}">{fmtDelta(tree.delta)}</div>
                <div class="hint">period-over-period</div>
            </div>
            <div class="panel card">
                <div class="label">Coverage</div>
                <div class="value mono">{tree.scored}/{tree.expected}</div>
                <div class="hint">
                    {(tree.coverage * 100).toFixed(0)}% of expected evidence scored
                </div>
            </div>
            <div class="panel card">
                <div class="label">Weakest member</div>
                <div class="value weakest">{tree.weakest ?? '—'}</div>
                <div class="hint">
                    <Sparkline points={sparkPoints} color={bandColor(tree.band)} />
                </div>
            </div>
        </div>
        <p class="meaning" data-testid="score-meaning">
            <strong>{COMPLIANCE_SCORE}.</strong>
            {COMPLIANCE_SCORE_LINE}
        </p>

        {#if node === ''}
            <Panel title="Domains — area ∝ experiments × criticality, hue = band (click to drill)">
                {#if tree.children.length === 0}
                    <State kind="empty">
                        No teams yet. An admin names your teams and services in the file org.yaml,
                        and their scores show here.
                    </State>
                {:else if treemapOption}
                    <EChart
                        id="score-treemap"
                        option={treemapOption}
                        height={420}
                        onclick={onTreemapClick}
                        label="Scores of {tree.name} as a treemap"
                    />
                {/if}
            </Panel>
        {:else}
            <Panel
                title={`${tree.name} — ${tree.children.length} direct member${tree.children.length === 1 ? '' : 's'}, weakest first`}
                scroll
            >
                {#if tree.children.length === 0}
                    <State kind="empty">No members below this node.</State>
                {:else}
                    <table class="data">
                        <thead>
                            <tr>
                                <th>Member</th><th>Score</th><th>Band</th><th>Δ</th><th>
                                    Sparkline
                                </th>
                                <th>Coverage</th><th>Weakest member</th>
                            </tr>
                        </thead>
                        <tbody>
                            <tr class="self">
                                <td>
                                    {tree.name}
                                    <span class="kind">({tree.kind}, this node)</span>
                                </td>
                                <td class="mono">{fmtScore(tree.score)}</td>
                                <td>
                                    <span class="bandg" style="color: {bandColor(tree.band)}">
                                        {bandGlyph(tree.band)}
                                    </span>
                                    {bandLabel(tree.band)}
                                </td>
                                <td class="mono delta {deltaClass(tree.delta)}">
                                    {fmtDelta(tree.delta)}
                                </td>
                                <td>
                                    <Sparkline
                                        points={sparkPoints}
                                        color={bandColor(tree.band)}
                                        width={110}
                                        height={26}
                                    />
                                </td>
                                <td class="mono">{tree.scored}/{tree.expected}</td>
                                <td>{tree.weakest ?? '—'}</td>
                            </tr>
                            {#each tree.children as c (c.path)}
                                <tr class="clickable" onclick={onRow(() => drill(c.path))}>
                                    <td>
                                        <span class="indent">└</span>
                                        <a
                                            class="row-link"
                                            href={nodeHref(c.path)}
                                            data-sveltekit-reset="false"
                                        >
                                            {c.name}
                                        </a>
                                        <span class="kind">({c.kind})</span>
                                    </td>
                                    <td class="mono">{fmtScore(c.score)}</td>
                                    <td>
                                        <span class="bandg" style="color: {bandColor(c.band)}">
                                            {bandGlyph(c.band)}
                                        </span>
                                        {bandLabel(c.band)}
                                    </td>
                                    <td class="mono" style="color: var(--text-faint)">—</td>
                                    <td style="color: var(--text-faint)">—</td>
                                    <td class="mono">{c.scored}/{c.expected}</td>
                                    <td>{c.weakest ?? '—'}</td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                {/if}
            </Panel>
        {/if}
    {/if}
</TabPanel>

<style>
    .crumbs {
        display: flex;
        align-items: center;
        gap: var(--space-1);
        margin-left: var(--space-3);
    }
    .crumbs button {
        background: none;
        border: none;
        color: var(--accent);
        cursor: pointer;
        font-size: var(--font-size-md);
        padding: var(--space-1);
    }
    .crumbs button.current {
        color: var(--text);
        font-weight: var(--font-weight-strong);
    }
    .crumbs .sep {
        color: var(--text-faint);
    }
    .controls {
        margin-left: auto;
    }
    .cards {
        display: grid;
        grid-template-columns: repeat(4, 1fr);
        gap: var(--space-3);
        margin-bottom: var(--space-3);
    }
    @media (max-width: 800px) {
        .cards {
            grid-template-columns: repeat(2, 1fr);
        }
    }
    .card .label {
        color: var(--text-dim);
        font-size: var(--font-size-3xs);
        text-transform: uppercase;
        letter-spacing: var(--letter-spacing-md);
        margin-bottom: var(--space-2);
    }
    .card .value {
        font-size: var(--font-size-3xl);
        font-weight: var(--font-weight-strong);
    }
    .card .value.weakest {
        font-size: var(--font-size-xl);
        font-weight: var(--font-weight-medium);
        word-break: break-word;
    }
    .card .glyph {
        margin-right: var(--space-2);
        font-size: var(--font-size-2xl);
    }
    .card .hint {
        color: var(--text-faint);
        font-size: var(--font-size-xs);
        margin-top: var(--space-1);
    }
    .meaning {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        margin: 0 0 var(--space-3);
    }
    .kind {
        color: var(--text-faint);
        font-size: var(--font-size-xs);
    }
    .indent {
        color: var(--text-faint);
        margin-right: var(--space-1);
    }
    tr.self {
        background: var(--bg-raised);
    }
    .bandg {
        font-size: var(--font-size-xs);
    }
</style>
