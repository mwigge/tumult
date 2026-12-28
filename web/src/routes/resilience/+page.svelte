<script lang="ts">
    // Resilience: the executive opening view. Ranked risks and discipline
    // coverage gaps first (the passive scan runs with no faults), then the
    // continuous resilience score per target (/api/posture). Operators can
    // accept a finding for a while; suppressions are hash-chained server side.
    import { onMount } from 'svelte';
    import { goto } from '$app/navigation';
    import { api, fmtAgo } from '#lib/api.js';
    import { authorHref, launchHref, type Aim } from '#lib/author.js';
    import { draftHref } from '#lib/drafts.js';
    import { errorText } from '#lib/manual.js';
    import type { EChartsCoreOption } from '#lib/echarts.js';
    import { chartTheme, chartTokens, followTheme } from '#lib/echarts.js';
    import type { LegendItem } from '#lib/legend.js';
    import { coverageLabels, disciplineLabel, stackedLabel } from '#lib/coverage.js';
    import { fmtValue } from '#lib/evidence.js';
    import { sparkTrend } from '#lib/org-score.js';
    import {
        COMPLIANCE_SCORE,
        COMPLIANCE_SCORE_LINE,
        RESILIENCE_SCORE,
        RESILIENCE_SCORE_LINE,
    } from '#lib/score-names.js';
    import { strong, tip, tipFormatter } from '#lib/tooltip.js';
    import type {
        ConformanceReport,
        MeResponse,
        PostureResponse,
        Risk,
        RiskReport,
        ScoreTree,
    } from '#lib/types.js';
    import AlertSuggestions from '#lib/components/AlertSuggestions.svelte';
    import Badge from '#lib/components/Badge.svelte';
    import ChartLegend from '#lib/components/ChartLegend.svelte';
    import EChart from '#lib/components/EChart.svelte';
    import FanChart from '#lib/components/FanChart.svelte';
    import type { FanSeries } from '#lib/components/FanChart.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';

    let posture: PostureResponse | null = $state(null);
    let report: RiskReport | null = $state(null);
    let tree: ScoreTree | null = $state(null);
    let conformance: ConformanceReport | null = $state(null);
    const TREND_RANGE = '14d';
    const TREND_MS = 14 * 86_400_000;
    let error: string | null = $state(null);
    let me = $state<MeResponse | null>(null);
    let showSuppressed = $state(false);

    // Suppression form state: which risk, the reason and the expiry.
    let suppressing: string | null = $state(null);
    let reason = $state('');
    let days = $state(30);
    let actor = $state('');
    let submitting = $state(false);
    let formError: string | null = $state(null);

    const canSuppress = $derived(
        me ? !me.auth_required || (!!me.role && me.role !== 'viewer') : false,
    );
    const authOpen = $derived(me ? !me.auth_required : false);

    async function load() {
        error = null;
        try {
            [posture, report] = await Promise.all([api.posture(), api.risks()]);
        } catch (e) {
            error = String(e);
        }
        // The trend is decoration; its failure never hides the scan.
        api.scoreTree('', TREND_RANGE)
            .then((t) => (tree = t))
            .catch(() => (tree = null));
        api.otelConformance('24h')
            .then((c) => (conformance = c))
            .catch(() => (conformance = null));
    }

    $effect(() => {
        load();
        api.me()
            .then((m) => (me = m))
            .catch(() => (me = null));
    });

    function openSuppress(r: Risk) {
        suppressing = r.id;
        reason = '';
        days = 30;
        formError = null;
    }

    async function submitSuppress() {
        if (!suppressing) return;
        submitting = true;
        formError = null;
        try {
            await api.suppressRisk(
                suppressing,
                reason,
                days > 0 ? days : undefined,
                authOpen ? actor : undefined,
            );
            suppressing = null;
            await load();
        } catch (e) {
            formError = String(e);
        } finally {
            submitting = false;
        }
    }

    // The finding that a test is being made for, and why none was made.
    let making = $state<string | null>(null);
    let notMade = $state<{ id: string; why: string } | null>(null);

    /** One click from a finding to a test of its target: the draft that fits
        it, or the test that was there, ready for its dry run. */
    async function makeTest(r: Risk) {
        if (making) return;
        making = r.id;
        notMade = null;
        try {
            const { experiment } = await api.testForRisk(r.id);
            await goto(
                experiment.draft
                    ? draftHref(experiment.draft)
                    : launchHref(experiment.registry_id, aimOfRisk(r)),
            );
        } catch (e) {
            notMade = { id: r.id, why: errorText(e) };
        } finally {
            making = null;
        }
    }
    /** Whether the finding asks for a test that Author has a fault for. */
    const pickable = (r: Risk) => !!r.recommended_kind && r.recommended_kind !== 'security';
    const aimOfRisk = (r: Risk): Aim => ({
        target: r.target ?? '',
        environment: r.environment ?? '',
    });

    // The charts are drawn in the colours of the theme in force.
    let theme = $state(chartTheme());
    onMount(() => followTheme((next) => (theme = next)));
    const t = $derived(chartTokens(theme));
    // The three states of a coverage cell in the order of their value, each
    // in the colour the heatmap and its legend draw it in.
    const coverageStates: LegendItem[] = $derived([
        { label: 'missing', color: t.fail },
        { label: 'stale', color: t.warn },
        { label: 'covered', color: t.ok },
    ]);
    const statusValue: Record<string, number> = $derived(
        Object.fromEntries(coverageStates.map((state, value) => [state.label, value])),
    );
    const axisName = $derived({ color: t.text });

    // Coverage heatmap: targets × disciplines, hue = covered / stale / missing.
    const heatmapOption: EChartsCoreOption | null = $derived.by(() => {
        if (!report) return null;
        const kinds = report.coverage.kinds;
        const targets = coverageLabels(report.coverage.targets);
        const data = report.coverage.targets.flatMap((c, y) =>
            c.cells.map((cell) => [kinds.indexOf(cell.kind), y, statusValue[cell.status] ?? 0]),
        );
        return {
            grid: { left: 150, right: 16, top: 26, bottom: 58 },
            tooltip: {
                formatter: tipFormatter((p: { data?: number[] }) => {
                    const [x, y, v] = p.data ?? [0, 0, 0];
                    const status = coverageStates[v]?.label ?? '';
                    return tip([strong(targets[y]), ` · ${disciplineLabel(kinds[x])}`], status);
                }),
            },
            xAxis: {
                type: 'category',
                data: kinds.map(disciplineLabel),
                name: 'discipline',
                nameLocation: 'middle',
                nameGap: 40,
                nameTextStyle: axisName,
                // Name every column; a bundled name goes on two lines
                // instead of being skipped or running into its neighbour.
                axisLabel: { interval: 0, formatter: stackedLabel },
            },
            yAxis: {
                type: 'category',
                data: targets,
                name: 'target',
                nameTextStyle: { ...axisName, align: 'right' },
            },
            visualMap: {
                show: false,
                min: 0,
                max: coverageStates.length - 1,
                inRange: { color: coverageStates.map((state) => state.color) },
            },
            series: [
                {
                    type: 'heatmap',
                    data,
                    itemStyle: { borderColor: 'transparent', borderWidth: 2 },
                },
            ],
        };
    });

    // Discipline coverage ratio across the portfolio.
    const radarOption: EChartsCoreOption | null = $derived.by(() => {
        if (!report) return null;
        const kinds = report.coverage.portfolio;
        return {
            tooltip: {},
            radar: {
                indicator: kinds.map((k) => ({ name: disciplineLabel(k.kind), max: 1 })),
                axisName: { color: t.text },
                splitLine: { lineStyle: { color: t.split } },
                splitArea: { show: false },
                axisLine: { lineStyle: { color: t.axis } },
            },
            series: [
                {
                    type: 'radar',
                    data: [{ value: kinds.map((k) => k.ratio), name: 'coverage' }],
                    areaStyle: { color: t.accent, opacity: 0.25 },
                    lineStyle: { color: t.accent },
                    itemStyle: { color: t.accent },
                },
            ],
        };
    });

    const pct = (v: number | null) => (v == null ? '–' : `${Math.round(v)}`);

    // What the cell of an objective with no margin counts as.
    const NO_MARGIN = { met: 0.5, breached: -0.5, other: 0 } as const;
    // The margin scale, low to high, each part in the colour the heatmap
    // and its legend draw it in.
    const marginScale: LegendItem[] = $derived([
        { label: 'margin on the bad side', color: t.fail },
        { label: 'margin near zero', color: t.warn },
        { label: 'margin on the good side', color: t.ok },
    ]);
    const nfrLegend: LegendItem[] = $derived([
        ...marginScale,
        {
            label: `no margin: met counts as ${NO_MARGIN.met}, breached as ${NO_MARGIN.breached}, any other verdict as ${NO_MARGIN.other}`,
        },
    ]);

    // NFR heatmap: targets × objectives, hue = margin (negative = breached).
    const nfrOption: EChartsCoreOption | null = $derived.by(() => {
        if (!posture || posture.nfrs.length === 0) return null;
        const ids = [...new Set(posture.nfrs.map((n) => n.nfr_id))];
        const targets = [...new Set(posture.nfrs.map((n) => n.target))];
        const cells = posture.nfrs;
        const value = (n: (typeof cells)[number]) =>
            n.margin ??
            (n.state === 'met'
                ? NO_MARGIN.met
                : n.state === 'breached'
                  ? NO_MARGIN.breached
                  : NO_MARGIN.other);
        const span = Math.max(1, ...cells.map((n) => Math.abs(value(n))));
        return {
            grid: { left: 110, right: 16, top: 26, bottom: 96 },
            tooltip: {
                formatter: tipFormatter((p: { data?: (number | string)[] }) => {
                    const i = Number(p.data?.[3] ?? -1);
                    const n = cells[i];
                    if (!n) return null;
                    const observed =
                        n.observed != null
                            ? ` · observed ${fmtValue(n.observed)} vs ${fmtValue(n.threshold)}`
                            : '';
                    const margin = n.margin != null ? ` · margin ${fmtValue(n.margin)}` : '';
                    return tip(
                        [strong(n.target), ` · ${n.nfr_id} (${n.experiment})`],
                        `${n.state}${observed}${margin}`,
                    );
                }),
            },
            xAxis: {
                type: 'category',
                data: ids,
                name: 'objective',
                nameLocation: 'middle',
                nameGap: 78,
                nameTextStyle: axisName,
                // Every objective is a named column. An id is long and has
                // no place to break at, so the ids are written at a slant,
                // and a very long one is cut (the tooltip has all of it).
                axisLabel: {
                    interval: 0,
                    rotate: 40,
                    width: 96,
                    overflow: 'truncate',
                },
            },
            yAxis: {
                type: 'category',
                data: targets,
                name: 'target',
                nameTextStyle: { ...axisName, align: 'right' },
            },
            visualMap: {
                show: false,
                // The margin of a cell. Without this the scale reads the
                // last value of a cell, which is its place in the list.
                dimension: 2,
                min: -span,
                max: span,
                inRange: { color: marginScale.map((part) => part.color) },
            },
            series: [
                {
                    type: 'heatmap',
                    data: cells.map((n, i) => [
                        ids.indexOf(n.nfr_id),
                        targets.indexOf(n.target),
                        value(n),
                        i,
                    ]),
                    itemStyle: { borderColor: 'transparent', borderWidth: 2 },
                },
            ],
        };
    });

    // Score trend over the range: bucket indices become timestamps ending now.
    const trend: FanSeries | null = $derived.by(() =>
        tree ? sparkTrend(tree.sparkline, TREND_MS, Date.now()) : null,
    );
</script>

<PageHeader title="Resilience">
    {#if report}
        <span class="muted">scanned {fmtAgo(report.as_of_ns)}</span>
    {/if}
</PageHeader>

<AlertSuggestions canAct={canSuppress} {authOpen} />

{#if error}
    <State kind="error">{error}</State>
{:else if !report || !posture}
    <State kind="loading">Scanning…</State>
{:else}
    <div class="grid cols-2">
        <Panel tag="section" title="Top risks" data-testid="risks">
            <div class="counts">
                <Badge tone="fail" label="{report.summary.critical + report.summary.high} high+" />
                <Badge tone="warn" label="{report.summary.medium} medium" />
                <Badge tone="neutral" label="{report.summary.low} low" />
                {#if report.summary.suppressed > 0}
                    <button class="link" onclick={() => (showSuppressed = !showSuppressed)}>
                        {report.summary.suppressed} suppressed
                    </button>
                {/if}
            </div>
            {#if report.risks.length === 0}
                <State kind="empty">No open findings.</State>
            {/if}
            <ol class="risks">
                {#each report.risks as r (r.id)}
                    <li>
                        <div class="row">
                            <Badge kind="finding" value={r.severity} />
                            <span class="title">{r.title}</span>
                            {#if r.target}
                                <span class="mono target">{r.target}</span>
                            {/if}
                            <span class="mono rank" title="rank">{r.rank}</span>
                            {#if canSuppress}
                                <button class="link" onclick={() => openSuppress(r)}>accept</button>
                            {/if}
                        </div>
                        <div class="detail">{r.detail}</div>
                        {#if r.recommended_kind || (canSuppress && r.test?.can_make)}
                            <div class="hint">
                                next:
                                {#if r.recommended_kind}
                                    run a <b>{disciplineLabel(r.recommended_kind)}</b> test
                                {/if}
                                {#if canSuppress && r.test?.can_make}
                                    <button
                                        class="link"
                                        disabled={making !== null}
                                        onclick={() => makeTest(r)}
                                    >
                                        {making === r.id ? 'making it…' : 'make this test'}
                                    </button>
                                    {#if pickable(r)}or{/if}
                                {/if}
                                {#if canSuppress && pickable(r)}
                                    <a href={authorHref('/author', aimOfRisk(r))}>
                                        pick the fault yourself
                                    </a>
                                {/if}
                            </div>
                            {#if canSuppress && pickable(r) && r.test?.can_make === false}
                                <div class="hint" data-testid="no-test">
                                    {r.test.what_to_do}
                                    <details>
                                        <summary>why</summary>
                                        <p>{r.test.why_not}</p>
                                    </details>
                                </div>
                            {/if}
                            {#if notMade?.id === r.id}
                                <div class="hint" role="alert" data-testid="test-not-made">
                                    Tumult could not make this test, so pick the fault yourself.
                                    Why: {notMade.why}
                                </div>
                            {/if}
                        {/if}
                        {#if suppressing === r.id}
                            <form
                                class="suppress"
                                onsubmit={(e) => {
                                    e.preventDefault();
                                    submitSuppress();
                                }}
                            >
                                <input
                                    aria-label="Reason"
                                    placeholder="reason (why this is accepted)"
                                    bind:value={reason}
                                    required
                                    maxlength="500"
                                />
                                <label>
                                    days
                                    <input type="number" min="0" max="3650" bind:value={days} />
                                </label>
                                {#if authOpen}
                                    <input
                                        aria-label="Your name"
                                        placeholder="your name"
                                        bind:value={actor}
                                        required
                                    />
                                {/if}
                                <button type="submit" disabled={submitting}>Accept</button>
                                <button
                                    type="button"
                                    class="link"
                                    onclick={() => (suppressing = null)}
                                >
                                    cancel
                                </button>
                                {#if formError}
                                    <span class="form-error">{formError}</span>
                                {/if}
                            </form>
                        {/if}
                    </li>
                {/each}
            </ol>
            {#if showSuppressed && report.suppressed.length > 0}
                <h2>Accepted for now</h2>
                <ol class="risks muted">
                    {#each report.suppressed as r (r.id)}
                        <li>
                            <div class="row">
                                <Badge tone="neutral" label={r.severity} />
                                <span class="title">{r.title}</span>
                                {#if r.target}<span class="mono target">{r.target}</span>{/if}
                            </div>
                            {#if r.suppression}
                                <div class="detail">
                                    {r.suppression.reason} — {r.suppression.actor},
                                    {r.suppression.expires_at_ns
                                        ? `until ${new Date(r.suppression.expires_at_ns / 1e6).toLocaleDateString()}`
                                        : 'no expiry'}
                                </div>
                            {/if}
                        </li>
                    {/each}
                </ol>
            {/if}
        </Panel>

        <Panel tag="section" title="Coverage gaps">
            {#if report.coverage.targets.length === 0}
                <State kind="empty">
                    Nothing is tested yet. Run an experiment that names its target, and it shows
                    here.
                </State>
            {:else}
                {#if heatmapOption}
                    <EChart
                        option={heatmapOption}
                        id="coverage"
                        label="Evidence coverage per target and discipline"
                        height={Math.max(160, 28 * report.coverage.targets.length + 94)}
                    />
                    <ChartLegend id="coverage" items={coverageStates} />
                {/if}
                {#if radarOption}
                    <EChart
                        option={radarOption}
                        id="coverage-radar"
                        height={240}
                        label="Evidence coverage per discipline: the share of targets covered, from 0 to 1"
                    />
                {/if}
            {/if}
        </Panel>
    </div>

    {#if nfrOption || trend}
        <div class="grid cols-2 below">
            {#if nfrOption}
                <Panel tag="section" title="Objectives" data-testid="nfrs">
                    <EChart
                        option={nfrOption}
                        id="nfr"
                        label="Objective verdicts per target"
                        height={Math.max(
                            160,
                            28 * new Set(posture.nfrs.map((n) => n.target)).size + 132,
                        )}
                    />
                    <ChartLegend id="nfr" items={nfrLegend} />
                </Panel>
            {/if}
            {#if trend}
                <Panel
                    tag="section"
                    title={`${COMPLIANCE_SCORE}, ${TREND_RANGE}`}
                    data-testid="trend"
                >
                    <p class="muted meaning">{COMPLIANCE_SCORE_LINE}</p>
                    <FanChart
                        series={trend}
                        name={COMPLIANCE_SCORE}
                        unit="score"
                        id="trend"
                        height={220}
                        label="{COMPLIANCE_SCORE} over {TREND_RANGE}"
                    />
                </Panel>
            {/if}
        </div>
    {/if}

    {#if conformance && conformance.services.length > 0}
        <section class="panel below" data-testid="conformance" data-scroll>
            <h2>Telemetry contract, {conformance.range}</h2>
            <div class="counts">
                <Badge tone="ok" label="{conformance.summary.spine} spine" />
                <Badge tone="warn" label="{conformance.summary.target} target" />
                <Badge tone="fail" label="{conformance.summary.none} none" />
                <span class="muted">
                    services whose every span carried the target, the ICT spine, or neither
                </span>
            </div>
            <div class="table-frame">
                <table class="data" aria-label="Telemetry contract by service">
                    <thead>
                        <tr>
                            <th scope="col">Service</th>
                            <th scope="col" class="num">Spans</th>
                            <th scope="col">Level</th>
                            <th scope="col">Missing</th>
                        </tr>
                    </thead>
                    <tbody>
                        {#each conformance.services as svc (svc.service)}
                            <tr>
                                <th scope="row" class="mono">{svc.service}</th>
                                <td class="mono num">{svc.spans.toLocaleString('en-US')}</td>
                                <td><Badge kind="level" value={svc.level} /></td>
                                <td class="mono missing">{svc.missing.join(', ') || '–'}</td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            </div>
            <div class="malformed" data-testid="malformed-ids">
                {#if (conformance.malformed_entity_ids ?? []).length === 0}
                    <Badge tone="ok" label="0 malformed ict.entity.id" />
                    <span class="muted">
                        every id received matches
                        <span class="mono">
                            {conformance.entity_id_pattern ?? 'the canonical form'}
                        </span>
                    </span>
                {:else}
                    <Badge
                        tone="fail"
                        label="{conformance.malformed_entity_ids
                            .length}{conformance.malformed_entity_ids_truncated
                            ? '+'
                            : ''} malformed ict.entity.id"
                    />
                    <span class="muted">
                        stored as received; fix them at the sender (expected
                        <span class="mono">{conformance.entity_id_pattern}</span>, e.g. cif-0042)
                    </span>
                    <ul>
                        {#each conformance.malformed_entity_ids as bad, i (i)}
                            <li>
                                <span class="mono">{bad.entity_id}{bad.truncated ? '…' : ''}</span>
                                from
                                <span class="mono">{bad.service}</span>, {bad.spans} spans:
                                {bad.reason}
                            </li>
                        {/each}
                    </ul>
                {/if}
            </div>
        </section>
    {/if}

    <section class="panel score" data-testid="posture" data-scroll>
        <h2>{RESILIENCE_SCORE}</h2>
        <p class="muted meaning">{RESILIENCE_SCORE_LINE}</p>
        <div class="headline">
            <span class="value mono">{posture.posture.score.toFixed(1)}</span>
            <Badge kind="band" value={posture.posture.band} />
        </div>
        {#if posture.posture.targets.length > 0}
            <div class="table-frame">
                <table class="data" aria-label="{RESILIENCE_SCORE} by target">
                    <thead>
                        <tr>
                            <th scope="col">Target</th>
                            <th scope="col">Env</th>
                            <th scope="col" class="num">Score</th>
                            <th scope="col" class="num">NFR</th>
                            <th scope="col" class="num">Coverage</th>
                            <th scope="col" class="num">Freshness</th>
                            <th scope="col" class="num">Recovery</th>
                        </tr>
                    </thead>
                    <tbody>
                        {#each posture.posture.targets as tp (tp.target + (tp.environment ?? ''))}
                            <tr>
                                <th scope="row" class="mono">{tp.target}</th>
                                <td class="mono">{tp.environment ?? '–'}</td>
                                <td class="num">
                                    <Badge
                                        kind="band"
                                        value={tp.band}
                                        label={tp.score.toFixed(1)}
                                    />
                                </td>
                                <td class="mono num">{pct(tp.components.nfr)}</td>
                                <td class="mono num">{pct(tp.components.coverage)}</td>
                                <td class="mono num">{pct(tp.components.freshness)}</td>
                                <td class="mono num">{pct(tp.components.recovery)}</td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            </div>
        {/if}
    </section>
{/if}

<style>
    .muted {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .meaning {
        margin: 0 0 var(--space-3);
    }
    .counts {
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-2);
        align-items: center;
        margin-bottom: var(--space-3);
    }
    .risks {
        list-style: none;
        margin: 0;
        padding: 0;
    }
    .risks li {
        padding: var(--space-2) 0;
        border-top: var(--border-width-sm) solid var(--border);
    }
    .risks .row {
        display: flex;
        align-items: baseline;
        gap: var(--space-2);
        min-width: 0;
    }
    /* A long title or detail wraps, even within a word, so the panel is
       never wider than a phone and the accept button stays on screen. */
    .risks .title {
        font-weight: var(--font-weight-strong);
        flex: 1;
        min-width: 0;
        overflow-wrap: anywhere;
    }
    /* Below sm the title has a line of its own, and the badge, the target
       and the accept button go on the line under it. */
    @media (max-width: 800px) {
        .risks .row {
            flex-wrap: wrap;
        }
        .risks .title {
            flex-basis: 100%;
            order: -1;
        }
    }
    .risks .target,
    .risks .rank {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .risks .detail {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
        margin-top: var(--space-1);
        overflow-wrap: anywhere;
    }
    .risks .hint {
        color: var(--text-faint);
        font-size: var(--font-size-xs);
        margin-top: var(--space-1);
        overflow-wrap: anywhere;
    }
    .risks details {
        display: inline;
    }
    .risks summary {
        display: inline;
        color: var(--accent);
        cursor: pointer;
    }
    .risks details p {
        margin: var(--space-1) 0 0;
    }
    .link {
        background: none;
        border: none;
        color: var(--accent);
        cursor: pointer;
        padding: 0;
        font: inherit;
        font-size: var(--font-size-xs);
    }
    .suppress {
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-2);
        align-items: center;
        margin-top: var(--space-2);
    }
    .suppress input {
        background: var(--bg-raised);
        color: var(--text);
        border: var(--border-width-sm) solid var(--border-input);
        border-radius: var(--radius-md);
        padding: var(--space-1) var(--space-2);
        font: inherit;
    }
    .suppress input[type='number'] {
        width: 64px;
    }
    .suppress label {
        display: flex;
        gap: var(--space-2);
        align-items: center;
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .suppress button[type='submit'] {
        background: var(--accent-dim);
        color: var(--on-accent);
        border: none;
        border-radius: var(--radius-md);
        padding: var(--space-1) var(--space-3);
        cursor: pointer;
    }
    .missing {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .form-error {
        color: var(--fail);
        font-size: var(--font-size-xs);
    }
    .score,
    .below {
        margin-top: var(--space-4);
    }
    .headline {
        display: flex;
        align-items: baseline;
        gap: var(--space-3);
        margin-bottom: var(--space-3);
    }
    .headline .value {
        font-size: var(--font-size-4xl);
        font-weight: var(--font-weight-strong);
    }
    .malformed {
        margin-top: var(--space-3);
        font-size: var(--font-size-xs);
    }
    .malformed ul {
        margin: var(--space-2) 0 0;
        padding-left: var(--space-5);
    }
</style>
