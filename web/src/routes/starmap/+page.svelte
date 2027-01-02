<script lang="ts">
    // Star Map: one graph of everything Tumult knows, from the organisation
    // at the centre out to workloads, with the evidence, risk,
    // conformance and layers lenses over the same nodes. Positions come from the pure
    // `layoutStar` and `spread`, so the map looks the same on every load. With
    // `view=blast` the map is the blast radius of its focus: the target and what
    // depends on it, in the places of `layoutBlast`. Range, environment, lens,
    // selection, focus and view live in the URL. The canvas
    // cannot be reached from the keyboard, so the same nodes are also a
    // list of buttons below it. The map reloads every 30 seconds while the
    // page is visible, and on the Refresh button. A reload keeps each node
    // where it was (`keepPlaces`); only a new node gets a new place.
    import { onMount, tick, untrack } from 'svelte';
    import { page } from '$app/state';
    import { goto } from '$app/navigation';
    import { api } from '#lib/api.js';
    import type { StarEdge, StarKind, StarMap, StarNode } from '#lib/types.js';
    import RangeSwitch from '#lib/components/RangeSwitch.svelte';
    import Segmented from '#lib/components/Segmented.svelte';
    import EChart from '#lib/components/EChart.svelte';
    import LayerMapKey from '#lib/components/LayerMapKey.svelte';
    import StarDrawer from '#lib/components/StarDrawer.svelte';
    import { chartTheme, chartTokens, followTheme } from '#lib/echarts.js';
    import type { ChartTheme, EChartsCoreOption } from '#lib/echarts.js';
    import { dependsText, sameText } from '#lib/blast-radius.js';
    import {
        blastNote,
        blastNotes,
        blastText,
        layoutBlast,
        listBlast,
    } from '#lib/starmap/blast.js';
    import { spread } from '#lib/starmap/force.js';
    import { keepPlaces } from '#lib/starmap/keep.js';
    import { layoutStar } from '#lib/starmap/layout.js';
    import type { Point } from '#lib/starmap/layout.js';
    import { listNodes, twinEnvs } from '#lib/starmap/list.js';
    import { sameAs } from '#lib/starmap/same.js';
    import {
        legendKinds,
        legendRels,
        linksAt,
        starSeries,
        statusKey,
        tipPlace,
    } from '#lib/starmap/option.js';
    import type { Rect } from '#lib/starmap/option.js';
    import { layerWords } from '#lib/layer.js';
    import { RANGES } from '#lib/ranges.js';
    import { clockTime, everyWhileVisible, REFRESH_MS } from '#lib/refresh.js';
    import type { Ticker } from '#lib/refresh.js';
    import { tipFormatter } from '#lib/tooltip.js';
    import type { Tip } from '#lib/tooltip.js';
    import {
        LENSES,
        edgeTooltipHtml,
        kindWord,
        spineTooltipHtml,
        tooltipHtml,
    } from '#lib/starmap/style.js';
    import type { Lens, RelKey, StyleContext } from '#lib/starmap/style.js';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import State from '#lib/components/State.svelte';

    const CLUSTER = 'cluster:';
    const BLAST = 'blast';
    /** Most buttons the node list renders at once; the filter narrows it. */
    const LISTED = 200;
    /** Size of the chart; the width is measured once it is on the page. */
    const CANVAS = { width: 1200, height: 800 };

    const param = (key: string) => page.url.searchParams.get(key) ?? '';
    const range = $derived(param('range') || '7d');
    const env = $derived(param('env'));
    const focus = $derived(param('focus'));
    const depth = $derived(param('depth'));
    const sel = $derived(param('sel'));
    const view = $derived(focus && param('view') === BLAST ? BLAST : '');
    const lens: Lens = $derived(LENSES.find((l) => l === param('lens')) ?? 'evidence');

    let map = $state<StarMap | null>(null);
    let error = $state<string | null>(null);
    let loading = $state(false);
    // The load that runs is a reload of the timer, which the page does not show.
    let quietly = $state(false);
    const busy = $derived(loading && !quietly);
    // When the map on screen was loaded, and why the last reload of it failed.
    let loadedAt: Date | null = $state(null);
    let stale: string | null = $state(null);
    // The query of the map on screen, and the number of the latest load:
    // the answer to an older load is dropped.
    let shownKey = '';
    let latest = 0;
    let ticker: Ticker | null = null;
    // The places of the whole map; a blast radius has its own.
    let positions: Map<string, Point> = $state.raw(new Map());
    // Environments seen so far, so the filter keeps its choices once one is set.
    let envs: string[] = $state([]);
    let theme: ChartTheme = $state(chartTheme());
    // Zoom of the map in quarter steps, rounded down: captions follow it.
    let detail = $state(1);
    // Width of the chart, to tell which edges are long enough for a caption.
    let width = $state(0);
    let filter = $state('');
    // Kinds switched off in the legend.
    let hidden: StarKind[] = $state([]);
    // Relations switched off in the legend.
    let hiddenRels: RelKey[] = $state([]);
    let listEl: HTMLElement | undefined = $state();
    let filterEl: HTMLInputElement | undefined = $state();

    onMount(() => followTheme((next) => (theme = next)));

    function place(m: StarMap): Map<string, Point> {
        const nodes = m.nodes.map((n) => ({ id: n.id, kind: n.kind, parent: n.parent }));
        const edges = m.edges.map((e) => ({ from: e.from, to: e.to }));
        return spread(nodes, edges, layoutStar(nodes, edges));
    }

    const ids = (m: StarMap) => m.nodes.map((n) => n.id);

    function remember(m: StarMap) {
        const seen = [...envs, m.env, ...m.nodes.map((n) => n.env)];
        const known = seen.filter((e): e is string => Boolean(e));
        envs = known.filter((e, i) => known.indexOf(e) === i).sort();
    }

    /** What the map is asked for: the range, environment, focus and depth of the URL. */
    function query(): Record<string, string> {
        return { range, env, focus, view, depth: focus && !view ? depth : '' };
    }

    /**
     * Load the map for `params`. When the screen shows the map of the same
     * query, a node keeps its place, and a failure keeps the map and only
     * says so. Another query lays the map out afresh. A reload of the
     * timer (`quiet`) changes nothing on screen until its answer is in.
     */
    function load(params: Record<string, string>, quiet: boolean) {
        const key = new URLSearchParams(params).toString();
        const again = key === shownKey && error === null;
        const ticket = ++latest;
        loading = true;
        quietly = quiet;
        if (!quiet && !again) error = null;
        ticker?.restart();
        api.starmap(params)
            .then((m) => {
                if (ticket !== latest) return;
                positions = again ? keepPlaces(positions, ids(m), () => place(m)) : place(m);
                shownKey = key;
                remember(m);
                map = m;
                loadedAt = new Date();
                error = null;
                stale = null;
                loading = false;
            })
            .catch((e: unknown) => {
                if (ticket !== latest) return;
                loading = false;
                if (again) stale = String(e);
                else error = String(e);
            });
    }

    /** Load the map on screen again. A load that runs already is shown, not sent twice. */
    function reload(quiet: boolean) {
        if (loading) {
            if (!quiet) quietly = false;
            return;
        }
        load(query(), quiet);
    }

    onMount(() => {
        ticker = everyWhileVisible(() => reload(true), REFRESH_MS);
        return () => ticker?.stop();
    });

    $effect(() => {
        const params = query();
        untrack(() => load(params, false));
        return () => {
            latest += 1;
        };
    });

    function setParams(changes: Record<string, string | null>) {
        // eslint-disable-next-line svelte/prefer-svelte-reactivity -- Local calculation; no retained reactive state.
        const params = new URLSearchParams(page.url.searchParams.toString());
        for (const [key, value] of Object.entries(changes)) {
            if (value) params.set(key, value);
            else params.delete(key);
        }
        return goto(`?${params}`, { replace: true, reset: false });
    }

    const selected: StarNode | null = $derived(map?.nodes.find((n) => n.id === sel) ?? null);

    /** The target of the blast radius on screen, with how the others depend on it. */
    const blast = $derived.by(() => {
        const target = map?.nodes.find((n) => n.id === map?.focus);
        return map?.blast && target ? { ...map.blast, target } : null;
    });
    const canvas = $derived({ width: width || CANVAS.width, height: CANVAS.height });
    const layout = $derived(
        map && blast
            ? layoutBlast(map.nodes, map.edges, blast.target.id, blast, canvas.width)
            : { at: positions, height: canvas.height, down: false },
    );

    const context: StyleContext = $derived({
        lens,
        tokens: chartTokens(theme),
        selected: sel || null,
        zoom: detail,
        nowNs: map?.as_of_ns ?? 0,
        layers: map?.layers?.nodes,
    });

    interface TipParams {
        dataType?: string;
        data?: { raw?: StarNode | StarEdge | null; source?: string; target?: string };
    }

    function edgeTipOf(data: NonNullable<TipParams['data']>): Tip | null {
        if (data.raw) return edgeTooltipHtml(data.raw as StarEdge);
        if (!data.source || !data.target) return null;
        return spineTooltipHtml(data.source, data.target);
    }

    function tipOf(p: TipParams): Tip | null {
        if (!p.data) return null;
        if (p.dataType === 'edge') return edgeTipOf(p.data);
        return p.data.raw ? tooltipHtml(p.data.raw as StarNode, context) : null;
    }

    /** What the canvas is, for a reader who cannot see it. */
    const described = $derived.by(() => {
        if (!map) return '';
        const c = map.counts;
        if (blast) {
            const said = blastText(map.nodes, blast.target.id, blast);
            return `${said} The node list below the map has every node.`;
        }
        return (
            `Star map of ${plural(c.nodes, 'node')} and ${plural(c.edges, 'edge')}: ` +
            `${c.risks_open} open risks, ${plural(c.gaps, 'gap')}. ` +
            'The node list below the map has every node.'
        );
    });

    const option: EChartsCoreOption = $derived.by(() => {
        if (!map || map.nodes.length === 0) return {};
        const series = starSeries({
            nodes: map.nodes,
            edges: map.edges,
            positions: layout.at,
            canvas: { width: canvas.width, height: layout.height },
            context,
            hidden: new Set(hidden),
            hiddenRels: new Set(hiddenRels),
            focused: Boolean(focus),
            light: theme === 'tumult-light',
            blast: blast
                ? {
                      target: blast.target.id,
                      notes: blastNotes(map.nodes, blast.target.id, blast),
                      above: layout.down,
                  }
                : undefined,
        });
        return {
            tooltip: {
                confine: true,
                position: placeTip,
                formatter: tipFormatter(tipOf),
            },
            series: [series],
        };
    });

    /** Links of the chart in the order it draws them, for a hover. */
    const drawnLinks = $derived.by(() => {
        const series = (option.series as { links?: { source: string; target: string }[] }[]) ?? [];
        return series[0]?.links ?? [];
    });

    function edgesOf(node: { data?: unknown }): number[] {
        const id = (node.data as { id?: string } | undefined)?.id;
        return id ? linksAt(drawnLinks, id) : [];
    }

    // Above the node, or beside it: never over its own caption.
    function placeTip(
        at: [number, number],
        _params: unknown,
        _el: unknown,
        rect: Rect | null,
        size: { contentSize: [number, number]; viewSize: [number, number] },
    ): [number, number] {
        const node = rect ?? { x: at[0] - 20, y: at[1] - 20, width: 40, height: 40 };
        return tipPlace(node, size.contentSize, size.viewSize);
    }

    const kinds = $derived(legendKinds(map?.nodes ?? []));
    const rels = $derived(
        legendRels(
            (map?.nodes ?? []).filter((n) => !hidden.includes(n.kind)),
            map?.edges ?? [],
            context.tokens,
        ),
    );

    function toggleRel(rel: RelKey) {
        hiddenRels = hiddenRels.includes(rel)
            ? hiddenRels.filter((r) => r !== rel)
            : [...hiddenRels, rel];
    }

    function toggleKind(kind: StarKind) {
        hidden = hidden.includes(kind) ? hidden.filter((k) => k !== kind) : [...hidden, kind];
    }

    interface NodeEvent {
        dataType?: string;
        data?: unknown;
    }

    function nodeOf(params: NodeEvent): StarNode | null {
        if (params.dataType !== 'node') return null;
        return (params.data as { raw?: StarNode } | undefined)?.raw ?? null;
    }

    /** A cluster stands for the nodes below its home; focusing there expands it. */
    const focusId = (id: string) => (id.startsWith(CLUSTER) ? id.slice(CLUSTER.length) : id);

    /** Select a node; a cluster has nothing of its own to show, so it expands. */
    function pick(n: StarNode) {
        if (n.kind === 'cluster') {
            setParams({ focus: focusId(n.id), sel: null });
            return;
        }
        setParams({ sel: n.id });
    }

    function onNode(params: NodeEvent) {
        const n = nodeOf(params);
        if (n) pick(n);
    }

    /** Close the drawer and hand the focus back to the node's button. */
    async function closeDrawer() {
        const id = sel;
        await setParams({ sel: null });
        await tick();
        const opener = listEl?.querySelector<HTMLElement>(`[data-node="${CSS.escape(id)}"]`);
        (opener ?? filterEl)?.focus();
    }

    function onNodeTwice(params: NodeEvent) {
        const n = nodeOf(params);
        if (n) setParams({ focus: focusId(n.id) });
    }

    function onRoam(view: { zoom: number }) {
        const next = Math.floor(view.zoom * 4) / 4;
        if (next !== detail) detail = next;
    }

    function plural(n: number, word: string) {
        return `${n} ${word}${n === 1 ? '' : 's'}`;
    }

    const matching = $derived.by(() => {
        const found = listNodes(map?.nodes ?? [], filter);
        return blast ? listBlast(found, blast.target.id, blast) : found;
    });
    const listed = $derived(matching.slice(0, LISTED));
    // Two nodes of one kind and name show their environment in the list.
    const twins = $derived(twinEnvs(map?.nodes ?? []));
</script>

<PageHeader title="Star Map">
    <span class="sub">
        {map ? `${plural(map.counts.nodes, 'node')} · ${plural(map.counts.edges, 'edge')}` : ''}
        {busy && map ? '· loading' : ''}
    </span>
    <div class="controls">
        <Segmented
            label="lens"
            options={LENSES}
            value={lens}
            onchange={(l) => setParams({ lens: l })}
        />
        <select
            aria-label="environment"
            value={env}
            onchange={(e) => setParams({ env: e.currentTarget.value, sel: null })}
        >
            <option value="">all environments</option>
            {#each env && !envs.includes(env) ? [env, ...envs] : envs as e (e)}
                <option value={e}>{e}</option>
            {/each}
        </select>
        <RangeSwitch value={range} ranges={RANGES} onchange={(r) => setParams({ range: r })} />
        <!-- aria-disabled, not disabled: a disabled button would lose the focus. -->
        <button class="btn" onclick={() => reload(false)} aria-disabled={busy}>
            {busy ? 'Refreshing…' : 'Refresh'}
        </button>
        <span class="note">
            {#if loadedAt}
                <span data-testid="starmap-updated">
                    Updated <time datetime={loadedAt.toISOString()}>{clockTime(loadedAt)}</time>
                </span>
            {/if}
            <span role="status" title={stale ?? undefined}>{stale ? '· reload failed' : ''}</span>
        </span>
    </div>
</PageHeader>

{#if blast}
    {const { target } = $derived(blast)}
    {const twins = $derived((map?.nodes ?? []).filter((n) => blast.same.includes(n.id)))}
    {const same = $derived(sameText(target.label, [target, ...twins]))}
    <div class="blast" data-testid="starmap-blast">
        <h2>Blast radius of {target.label}</h2>
        <p>
            {dependsText(target.label, blast)}
            {env ? `Shown is ${env}, and what names no environment.` : ''}
        </p>
        {#if same}<p>{same}</p>{/if}
        <p class="ways">
            <button
                onclick={() =>
                    setParams({ view: null, depth: String(blast.depth), env: blast.map_env })}
            >
                show everything around it
            </button>
            <button onclick={() => setParams({ view: null, focus: null, depth: null })}>
                show the whole map
            </button>
        </p>
    </div>
{:else if focus}
    <p class="focus">
        Showing the neighbourhood of <span class="mono">{focus}</span>
        <button
            onclick={() => setParams({ focus: null, depth: null, view: null })}
            aria-label="Clear focus"
        >
            show everything
        </button>
    </p>
{/if}

<div class="layout">
    <div class="panel map">
        {#if error}
            <State kind="error">Failed to load the star map: {error}</State>
        {:else if !map}
            <State kind="loading" height={CANVAS.height} />
        {:else if map.nodes.length === 0}
            <State kind="empty">
                {#if map.focus_found === false}
                    <span class="mono">{focus}</span> is unknown or out of scope.
                {:else if focus}
                    Nothing is visible around this node.
                {:else}
                    Nothing was seen in this window.
                {/if}
            </State>
        {:else}
            <div bind:clientWidth={width}>
                <EChart
                    id="starmap"
                    label={described}
                    {option}
                    height={layout.height}
                    merge
                    viewKey={`${view} ${focus}`}
                    onclick={onNode}
                    ondblclick={onNodeTwice}
                    onroam={onRoam}
                    {edgesOf}
                />
            </div>
            <p class="sub">
                Hover to see a node and its links. Click for evidence. Double-click to focus.
            </p>
            <p class="sub legend" data-testid="starmap-legend">
                risks: {map.counts.risks_open} open, {map.counts.risks_suppressed} suppressed ·
                {plural(map.counts.gaps, 'gap')}
                {#if map.counts.risks_unplaced > 0}
                    · {plural(map.counts.risks_unplaced, 'risk')} not on the map
                {/if}
                {#if map.counts.clustered > 0}
                    · {plural(map.counts.clustered, 'node')} collapsed into clusters
                {/if}
                {#if map.counts.pruned > 0}
                    · {plural(map.counts.pruned, 'node')} outside {blast
                        ? 'this view'
                        : 'the focus'}
                {/if}
                {#if map.truncated}
                    · incomplete: a source table is longer than its row limit
                {/if}
            </p>
            <div class="kinds" role="group" aria-label="node kinds" data-testid="starmap-kinds">
                {#each kinds as k (k.kind)}
                    <button
                        class="chip"
                        aria-pressed={!hidden.includes(k.kind)}
                        title="Show or hide this kind"
                        onclick={() => toggleKind(k.kind)}
                    >
                        <span class="dot" style="background: {k.color}"></span>
                        {k.name}
                        <span class="count">{k.count}</span>
                    </button>
                {/each}
            </div>
            <div class="kinds" role="group" aria-label="relations" data-testid="starmap-rels">
                {#each rels as r (r.rel)}
                    <button
                        class="chip"
                        aria-pressed={!hiddenRels.includes(r.rel)}
                        title="Show or hide this relation"
                        onclick={() => toggleRel(r.rel)}
                    >
                        <svg class="rel" width="30" height="10" aria-hidden="true">
                            <line
                                x1="1"
                                y1="5"
                                x2="23"
                                y2="5"
                                stroke={r.stroke.color}
                                stroke-width={r.stroke.width}
                                stroke-dasharray={r.stroke.type === 'solid'
                                    ? undefined
                                    : r.stroke.type.join(' ')}
                            />
                            <path d="M22 1 L29 5 L22 9 Z" fill={r.stroke.color} />
                        </svg>
                        <span class="mono">{r.name}</span>
                        <span class="count">{r.count}</span>
                    </button>
                {/each}
            </div>
            <ul class="key" aria-label="how to read the map" data-testid="starmap-key">
                {#each statusKey(lens) as k (k.status)}
                    <li><span class="ring {k.status}"></span>{k.mark} {k.text}</li>
                {/each}
                <li><span class="ring missing"></span>no evidence</li>
                <li><span class="ring stale"></span>stale evidence</li>
                <li><span class="ring suppressed"></span>only suppressed risks</li>
            </ul>
            {#if lens === 'layers' && map.layers}
                <LayerMapKey days={map.layers.days} />
            {/if}
            <p class="sub">{map.disclaimer}</p>
            <section class="nodes" aria-label="nodes" bind:this={listEl}>
                <div class="nodes-head">
                    <h2>Nodes</h2>
                    <input
                        type="search"
                        aria-label="Filter nodes"
                        placeholder="filter by name, id or kind"
                        bind:value={filter}
                        bind:this={filterEl}
                    />
                    <span class="sub" aria-live="polite">
                        {listed.length} of {matching.length}
                        {#if matching.length > listed.length}· filter to see the rest{/if}
                    </span>
                </div>
                <ul>
                    {#each listed as n (n.id)}
                        {const places = $derived(
                            lens === 'layers' ? map.layers?.nodes[n.id]?.places : undefined,
                        )}
                        <li>
                            <button
                                data-node={n.id}
                                aria-pressed={n.id === sel}
                                title={n.id}
                                onclick={() => pick(n)}
                            >
                                <span class="kind">{kindWord(n)}</span>
                                {n.label}
                                {#if twins.has(n.id)}<span class="kind">
                                        · {twins.get(n.id)}
                                    </span>{/if}
                                {#if places}<span class="note">{layerWords(places)}</span>{/if}
                                {#if blast}<span class="note">
                                        {blastNote(n, blast.target.id, blast)}
                                    </span>{/if}
                            </button>
                        </li>
                    {/each}
                </ul>
            </section>
        {/if}
    </div>
    {#if selected}
        <StarDrawer
            node={selected}
            same={sameAs(map, selected.id)}
            seen={map?.layers?.nodes[selected.id]}
            days={map?.layers?.days}
            {range}
            onclose={closeDrawer}
            onfocus={(id) => setParams({ focus: focusId(id) })}
        />
    {/if}
</div>

<style>
    .controls {
        margin-left: auto;
        display: flex;
        gap: var(--space-2);
        align-items: center;
        flex-wrap: wrap;
    }
    /* The size of the other controls in the row. */
    .controls .btn {
        padding: var(--space-1) var(--space-3);
        font-size: var(--font-size-xs);
    }
    .controls .btn[aria-disabled='true'] {
        opacity: 0.5;
        cursor: progress;
    }
    select {
        background: var(--bg-panel);
        color: var(--text);
        border: var(--border-width-sm) solid var(--border-input);
        border-radius: var(--radius-md);
        padding: var(--space-1) var(--space-2);
        font-size: var(--font-size-xs);
    }
    .layout {
        display: flex;
        gap: var(--space-4);
        align-items: flex-start;
        flex-wrap: wrap;
    }
    .map {
        flex: 1 1 520px;
        min-width: 0;
    }
    .sub {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        margin: var(--space-2) 0 0;
    }
    .kinds {
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-2);
        margin-top: var(--space-2);
    }
    .chip {
        display: inline-flex;
        align-items: center;
        gap: var(--space-2);
        background: var(--bg-panel);
        border: var(--border-width-sm) solid var(--border-strong);
        border-radius: var(--radius-pill);
        color: var(--text);
        cursor: pointer;
        font-size: var(--font-size-xs);
        padding: var(--space-0-5) var(--space-3) var(--space-0-5) var(--space-2);
        /* The font of a button, not the mono font of the global .chip. */
        font-family: revert;
    }
    /* A hidden kind or relation: struck through, with a dashed edge and quieter
       text that is still 4.5:1. A lower opacity would take it under AA. */
    .chip[aria-pressed='false'] {
        border-style: dashed;
        color: var(--text-faint);
        text-decoration: line-through;
    }
    .chip .dot {
        width: 12px;
        height: 12px;
        border-radius: var(--radius-round);
    }
    .chip .count {
        color: var(--text-dim);
        font-size: var(--font-size-3xs);
    }
    .key {
        list-style: none;
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-1) var(--space-4);
        margin: var(--space-2) 0 0;
        padding: 0;
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .key li {
        display: inline-flex;
        align-items: center;
        gap: var(--space-2);
    }
    .ring {
        box-sizing: border-box;
        width: 14px;
        height: 14px;
        border-radius: var(--radius-round);
        background: var(--border-strong);
        border: var(--border-width-md) solid var(--ok);
    }
    .ring.warn {
        border: 3px solid var(--warn);
    }
    .ring.fail {
        border: var(--border-width-lg) solid var(--fail);
    }
    .ring.missing {
        background: transparent;
        border: var(--border-width-md) dashed var(--text-dim);
    }
    .ring.stale {
        border: var(--border-width-md) dashed var(--warn);
    }
    .ring.suppressed {
        border: var(--border-width-md) dotted var(--text-dim);
    }
    .chip .rel {
        flex: none;
    }
    .chip .mono {
        font-size: var(--font-size-3xs);
    }
    .focus {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        margin: 0 0 var(--space-3);
    }
    .blast {
        margin: 0 0 var(--space-3);
    }
    .blast h2 {
        font-size: var(--font-size-lg);
        margin: 0;
    }
    .blast p {
        color: var(--text-dim);
        font-size: var(--font-size-md);
        margin: var(--space-1) 0 0;
        overflow-wrap: anywhere;
    }
    .blast button {
        background: transparent;
        border: none;
        color: var(--accent);
        cursor: pointer;
        font-size: var(--font-size-md);
        padding: 0;
    }
    .blast .ways {
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-1) var(--space-4);
    }
    .nodes .note {
        color: var(--text-dim);
        font-size: var(--font-size-3xs);
        margin-left: var(--space-1);
    }
    .focus button {
        background: transparent;
        border: none;
        color: var(--accent);
        cursor: pointer;
        font-size: var(--font-size-xs);
        padding: 0 0 0 var(--space-2);
    }
    .mono {
        font-family: var(--mono);
    }
    .nodes {
        margin-top: var(--space-4);
        border-top: var(--border-width-sm) solid var(--border);
        padding-top: var(--space-3);
    }
    .nodes-head {
        display: flex;
        gap: var(--space-3);
        align-items: center;
        flex-wrap: wrap;
    }
    .nodes-head h2 {
        font-size: var(--font-size-xs);
    }
    .nodes-head .sub {
        margin: 0;
    }
    .nodes ul {
        list-style: none;
        margin: var(--space-2) 0 0;
        padding: 0;
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-2);
        max-height: 180px;
        overflow-y: auto;
    }
    .nodes button {
        background: var(--bg-panel);
        border: var(--border-width-sm) solid var(--border-strong);
        border-radius: var(--radius-md);
        color: var(--text);
        cursor: pointer;
        font-size: var(--font-size-xs);
        padding: var(--space-1) var(--space-2);
    }
    .nodes button[aria-pressed='true'] {
        border-color: var(--accent);
        background: var(--bg-hover);
    }
    .nodes .kind {
        color: var(--text-dim);
        font-size: var(--font-size-3xs);
        margin-right: var(--space-1);
    }
</style>
