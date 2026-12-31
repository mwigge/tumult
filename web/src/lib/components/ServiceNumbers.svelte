<script lang="ts">
    // The numbers of a service: how fast it answers, how many requests it gets
    // and how many fail, with where each is heading. The readings come first
    // and alone, so a slow forecast service does not keep the chart waiting.
    // Then the line goes on as dashes with a band, and each run in the chart
    // gets the band that was expected from the readings before it. A closer look
    // at the run that left its band cuts off what makes the band a thin line.
    import { page } from '$app/state';
    import { goto } from '$app/navigation';
    import { onMount } from 'svelte';
    import { ApiError, api, fmtTs } from '#lib/api.js';
    import { chartTheme, chartTokens, followTheme } from '#lib/echarts.js';
    import type { LegendItem } from '#lib/legend.js';
    import { groupLegend, groupedOverlay, outcomeLineLegend, overlayRunId } from '#lib/overlays.js';
    import {
        FORECAST_GUIDE_URL,
        NUMBERS,
        SEND_GUIDE_URL,
        SERVICE_RANGES,
        aheadText,
        chartOf,
        closeUp,
        cutText,
        endOf,
        expectedText,
        fallbackText,
        farthestText,
        lastText,
        leftRun,
        leftWords,
        lengthText,
        numberNamed,
        numberOf,
        othersText,
        outsideText,
        rangeWords,
        runLook,
        runName,
        stepText,
        tooLittleText,
        type CloseUp,
    } from '#lib/service-numbers.js';
    import { modelName, predictions } from '#lib/sources.js';
    import type { ExperimentWindow, RunBands, ServiceList, ServiceSeries } from '#lib/types.js';
    import ChartLegend from './ChartLegend.svelte';
    import FanChart from './FanChart.svelte';
    import Panel from './Panel.svelte';
    import RangeSwitch from './RangeSwitch.svelte';
    import Segmented from './Segmented.svelte';
    import SourceBadge from './SourceBadge.svelte';
    import State from './State.svelte';
    import StateMark from './StateMark.svelte';

    const SPACED = 'margin-bottom: var(--space-4)';
    /** The space beside the plot of the chart, in pixels. */
    const BESIDE = 64;

    const asked = $derived(page.url.searchParams);
    const number = $derived(numberNamed(asked.get('number')));
    const time = $derived(asked.get('time') ?? '1h');
    const withForecast = $derived(asked.get('forecast') !== 'off');

    let list = $state<ServiceList | null>(null);
    let listError = $state<string | null>(null);
    let readings = $state<ServiceSeries | null>(null);
    let forecast = $state<ServiceSeries | null>(null);
    let compared = $state<RunBands | null>(null);
    let runs = $state<ExperimentWindow[]>([]);
    /** The service answered no request in this time. */
    let isEmpty = $state(false);
    let error = $state<string | null>(null);
    let forecastError = $state<string | null>(null);
    let width = $state(0);

    let theme = $state(chartTheme());
    onMount(() => followTheme((next) => (theme = next)));
    const tokens = $derived(chartTokens(theme));

    const words = (e: unknown): string => (e instanceof Error ? e.message : String(e));

    $effect(() => {
        let cancelled = false;
        list = null;
        listError = null;
        api.services(time)
            .then((found) => !cancelled && (list = found))
            .catch((e: unknown) => !cancelled && (listError = words(e)));
        return () => {
            cancelled = true;
        };
    });

    const service = $derived(asked.get('service') || (list?.services[0]?.name ?? ''));
    const known = $derived(list?.services.find(({ name }) => name === service));
    const route = $derived(asked.get('route') ?? '');
    // A service of one environment needs no choice, and only its runs count.
    const environment = $derived.by(() => {
        const [first, second] = known?.environments ?? [];
        return asked.get('environment') || (second === undefined ? (first ?? '') : '');
    });

    /** What the three reads ask for. */
    const query = $derived({
        metric: numberOf(number).metric,
        service,
        route,
        env: environment,
        range: time,
    });

    $effect(() => {
        const params = query;
        const ahead = withForecast;
        if (!known) return;
        let cancelled = false;
        const keep =
            <T,>(take: (value: T) => void) =>
            (value: T) => {
                if (!cancelled) take(value);
            };
        [readings, forecast, compared] = [null, null, null];
        [error, forecastError, isEmpty, runs] = [null, null, false, []];
        api.serviceSeries({ ...params, horizon: '0' })
            .then(keep((found: ServiceSeries) => (readings = found)))
            .catch(
                keep((e: unknown) => {
                    if (e instanceof ApiError && e.status === 404) isEmpty = true;
                    else error = words(e);
                }),
            );
        if (ahead) {
            const failed = keep((e: unknown) => {
                // No reading at all is said once, by the read above.
                if (!(e instanceof ApiError && e.status === 404)) forecastError = words(e);
            });
            api.serviceSeries(params)
                .then(keep((found: ServiceSeries) => (forecast = found)))
                .catch(failed);
            api.serviceRuns(params)
                .then(keep((found: RunBands) => (compared = found)))
                .catch(failed);
        }
        return () => {
            cancelled = true;
        };
    });

    const answer = $derived(forecast ?? readings);

    // The runs of the time that the chart shows.
    $effect(() => {
        const shown = readings;
        if (!shown) return;
        let cancelled = false;
        api.experimentWindows(shown.from_ms * 1e6, shown.to_ms * 1e6)
            .then((found) => {
                const here = (run: ExperimentWindow) =>
                    environment === '' || run.environment === environment;
                if (!cancelled) runs = found.runs.filter(here);
            })
            .catch((e: unknown) => {
                if (!cancelled) forecastError = `The runs could not be read. ${words(e)}`;
            });
        return () => {
            cancelled = true;
        };
    });

    function choose(changes: Record<string, string>) {
        // eslint-disable-next-line svelte/prefer-svelte-reactivity -- Local calculation; no retained reactive state.
        const params = new URLSearchParams(asked.toString());
        // A closer look is at one run of one number: another choice ends it.
        params.delete('look');
        for (const [key, value] of Object.entries(changes)) {
            if (value) params.set(key, value);
            else params.delete(key);
        }
        goto(`?${params}`, { replace: true, reset: false });
    }

    const stepMs = $derived((answer?.step_ns ?? 0) / 1e6);
    const chart = $derived(answer ? chartOf(number, answer, compared) : null);
    const left = $derived(compared ? leftRun(number, compared.runs) : null);
    const leftSentence = $derived(left ? leftWords(number, service, left) : null);
    const isClose = $derived(left !== null && asked.get('look') === 'closer');
    const view = $derived.by((): CloseUp | null => {
        if (!answer || !chart) return null;
        if (left && isClose) return closeUp(chart, left, stepMs);
        const max = endOf(answer.series.ts, stepMs);
        return { axis: { min: answer.from_ms, max }, limits: {} };
    });
    const cut = $derived(view ? cutText(number, view.limits) : null);
    const overlay = $derived(
        view ? groupedOverlay(runs, tokens, view.axis, width - BESIDE, left?.id) : null,
    );
    const measuredLegend = $derived<LegendItem[]>([
        { label: 'what the service did', color: tokens.text, mark: 'line' },
    ]);
    const predictedLegend = $derived<LegendItem[]>([
        { label: 'expected', color: tokens.accent, mark: 'dashed' },
        {
            label: 'expected band: 8 of 10 readings are in it (80 %)',
            color: `color-mix(in srgb, ${tokens.accent} 37%, transparent)`,
        },
    ]);

    const ahead = $derived(answer ? aheadText(number, answer) : null);
    const tooLittle = $derived(forecast ? tooLittleText(forecast) : null);
    /** Who made the forecast that is shown. */
    const maker = $derived(ahead === null ? null : (answer?.provenance ?? null));
    const runMakers = $derived(
        (compared?.runs ?? []).flatMap(({ provenance }) => provenance ?? []),
    );
    const predicted = $derived(
        predictions(
            maker?.model ?? null,
            runMakers.map(({ model }) => model),
        ),
    );
    const fallback = $derived(fallbackText(maker, 'this forecast'));
    const runFallback = $derived(
        fallbackText(
            runMakers.find((one) => one.fallback_reason) ?? null,
            'what was expected in some of these tests',
        ),
    );
    /** The time that is predicted, as far as the chart shows it. */
    const future = $derived.by(() => {
        if (!answer || !view || !maker || view.axis.max <= answer.to_ms) return undefined;
        const label = `Forecast by ${modelName(maker.model)}`;
        return { from: answer.to_ms, to: view.axis.max, label };
    });

    function onChartClick(params: { componentType?: string; data?: unknown }) {
        const id = overlayRunId(params);
        if (id) goto(`/experiments/${encodeURIComponent(id)}`);
    }
</script>

<Panel title="Your services" tag="section" style={SPACED} data-testid="service-numbers">
    <div class="controls">
        {#if service}
            <select
                aria-label="Service"
                value={service}
                onchange={(e) =>
                    choose({ service: e.currentTarget.value, route: '', environment: '' })}
            >
                {#if !known}<option value={service}>{service}</option>{/if}
                {#each list?.services ?? [] as { name } (name)}
                    <option value={name}>{name}</option>
                {/each}
            </select>
        {/if}
        {#if known}
            <select
                aria-label="Route"
                value={route}
                onchange={(e) => choose({ route: e.currentTarget.value })}
            >
                <option value="">all routes</option>
                {#if route && !known.routes.includes(route)}
                    <option value={route}>{route}</option>
                {/if}
                {#each known.routes as name (name)}
                    <option value={name}>{name}</option>
                {/each}
            </select>
            {#if known.environments.length > 1}
                <select
                    aria-label="Environment"
                    value={environment}
                    onchange={(e) => choose({ environment: e.currentTarget.value })}
                >
                    <option value="">all environments</option>
                    {#each known.environments as name (name)}
                        <option value={name}>{name}</option>
                    {/each}
                </select>
            {/if}
            <Segmented
                label="number"
                options={NUMBERS}
                value={number}
                onchange={(value) => choose({ number: value })}
            />
        {/if}
        <RangeSwitch
            value={time}
            ranges={SERVICE_RANGES}
            onchange={(value) => choose({ time: value })}
        />
        {#if known}
            <label class="check">
                <input
                    type="checkbox"
                    role="switch"
                    checked={withForecast}
                    onchange={(e) => choose({ forecast: e.currentTarget.checked ? '' : 'off' })}
                />
                Show forecast
            </label>
        {/if}
    </div>

    {#if listError}
        <State kind="error">Failed to read the services: {listError}</State>
    {:else if !list}
        <State kind="loading" height={320} />
    {:else if list.notice}
        <State kind="empty">{list.notice}</State>
    {:else if !service}
        <State kind="empty">
            No service answered a request in the {rangeWords(time)}. Choose a longer time, or
            <a href={SEND_GUIDE_URL}>send the requests of your service to Tumult</a>.
        </State>
    {:else if !known || isEmpty}
        <State kind="empty">
            Tumult saw no request to {service}{route ? `, ${route},` : ''} in the {rangeWords(
                time,
            )}. Choose another service or route, or a longer time.
        </State>
    {:else if error}
        <State kind="error">Failed to read the numbers of {service}: {error}</State>
    {:else if !answer || !chart}
        <State kind="loading" height={320} />
    {:else}
        {#if left && leftSentence}
            <div class="lead">
                <p data-testid="service-left">
                    {leftSentence.before}<a href={`/experiments/${encodeURIComponent(left.id)}`}>
                        “{runName(left)}”
                    </a>{leftSentence.after}
                </p>
                <button
                    type="button"
                    class="btn"
                    onclick={() => choose({ look: isClose ? '' : 'closer' })}
                >
                    {isClose ? `Show the ${rangeWords(time)}` : 'Look closer'}
                </button>
            </div>
        {/if}
        <div bind:clientWidth={width}>
            <FanChart
                id="service"
                series={chart}
                {stepMs}
                name="measured"
                unit={numberOf(number).unit}
                height={350}
                named={future}
                marks={future ? [{ at: future.from, label: 'now' }] : []}
                {overlay}
                overlayRows={2}
                axis={view?.axis}
                limits={view?.limits}
                onclick={onChartClick}
                label="{service}: {numberOf(number)
                    .about} The sentences and the table below say the same."
            />
        </div>
        {#if cut}<p class="dim" data-testid="service-cut">{cut}</p>{/if}
        <div class="legends">
            <div>
                <h3>Measured</h3>
                <ChartLegend id="service-measured" items={measuredLegend} />
            </div>
            {#each predicted as heading (heading)}
                <div>
                    <h3>{heading}</h3>
                    <ChartLegend id="service-predicted" items={predictedLegend} />
                </div>
            {/each}
        </div>
        {#if runs.length > 0}
            <p class="dim">Tests in this time, by how they ended. The line is the start:</p>
            <ChartLegend
                id="service-runs"
                items={[...outcomeLineLegend(tokens), groupLegend(tokens)]}
            />
        {/if}
        <p data-testid="service-measured">
            <SourceBadge model={null} />
            {numberOf(number).about}
            {answer ? lastText(number, answer) : ''}
        </p>
        <p class="dim" data-testid="service-step">{stepText(stepMs)}</p>
        {#if ahead && maker}
            <p data-testid="service-predicted">
                <SourceBadge model={maker.model} />
                {ahead}
                {fallback}
                <a href={FORECAST_GUIDE_URL}>How Tumult predicts</a>
            </p>
        {/if}
        {#if tooLittle}<p data-testid="service-too-little">{tooLittle}</p>{/if}
        {#if forecastError}
            <State kind="error">There is no forecast now. {forecastError}</State>
        {/if}
        {#if compared && compared.runs.length > 0}
            <h3>What {service} did while a test ran</h3>
            <div class="table-frame ruled" data-scroll>
                <table class="data" aria-label="What the service did while a test ran">
                    <thead>
                        <tr>
                            <th scope="col">Test</th>
                            <th scope="col">Start</th>
                            <th scope="col">How it did</th>
                            <th scope="col" class="num">Farthest reading</th>
                            <th scope="col" class="num">Expected then</th>
                            <th scope="col" class="num">Readings outside</th>
                        </tr>
                    </thead>
                    <tbody>
                        {#each compared.runs as run (run.id)}
                            <tr>
                                <th scope="row">
                                    <a href={`/experiments/${encodeURIComponent(run.id)}`}>
                                        {runName(run)}
                                    </a>
                                </th>
                                <td data-label="Start">{fmtTs(run.start_ms * 1e6)}</td>
                                <td data-label="How it did">
                                    <div>
                                        <StateMark look={runLook(number, run.went)} />
                                        {#if othersText(run)}
                                            <div class="dim">{othersText(run)}</div>
                                        {/if}
                                    </div>
                                </td>
                                <td class="num" data-label="Farthest reading">
                                    {farthestText(number, run)}
                                </td>
                                <td class="num" data-label="Expected then">
                                    <div>
                                        {expectedText(number, run)}
                                        {#if run.farthest && run.provenance}
                                            <div><SourceBadge model={run.provenance.model} /></div>
                                        {/if}
                                    </div>
                                </td>
                                <td class="num" data-label="Readings outside">
                                    {outsideText(run)}
                                </td>
                            </tr>
                        {/each}
                    </tbody>
                </table>
            </div>
            <p class="dim">
                What was expected comes from the readings before each test, one for each {lengthText(
                    compared.step_ns / 1e6,
                )}. A few readings a little outside are usual, so a short test counts only when one
                is far outside. Something else in the same time can be the cause.
                {#if compared.more_runs > 0}
                    The tests that left the band are first, then the newest. {compared.more_runs}
                    more {compared.more_runs === 1 ? 'test is' : 'tests are'} not compared.
                {/if}
                {runFallback}
            </p>
        {/if}
    {/if}
</Panel>

<style>
    .controls {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--space-2);
        margin-bottom: var(--space-3);
    }
    select {
        max-width: 100%;
    }
    .check {
        display: inline-flex;
        align-items: center;
        gap: var(--space-1);
        font-size: var(--font-size-sm);
    }
    p {
        margin: var(--space-2) 0 0;
        font-size: var(--font-size-sm);
        overflow-wrap: anywhere;
    }
    .lead {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        gap: var(--space-2) var(--space-3);
        margin-bottom: var(--space-3);
    }
    .lead p {
        margin: 0;
        font-weight: var(--font-weight-bold);
    }
    .lead .btn {
        padding: var(--space-1) var(--space-3);
        font-size: var(--font-size-sm);
    }
    .legends {
        display: flex;
        flex-wrap: wrap;
        gap: 0 var(--space-6);
    }
    .legends h3 {
        margin: var(--space-2) 0 0;
        font-size: var(--font-size-sm);
    }
    h3 {
        margin: var(--space-4) 0 var(--space-2);
        font-size: var(--font-size-md);
        overflow-wrap: anywhere;
    }
    td {
        white-space: nowrap;
    }
    .dim {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    /* On a phone each test is a block of rows: the name of a value, and the value. */
    @media (max-width: 800px) {
        table,
        tbody,
        tr {
            display: block;
        }
        thead {
            display: none;
        }
        tbody tr + tr {
            border-top: var(--border-width-sm) solid var(--border-input);
        }
        .table-frame.ruled table.data tbody tr > :is(th, td) {
            display: flex;
            justify-content: space-between;
            gap: var(--space-3);
            border: none;
            padding: var(--space-1) var(--space-2);
        }
        td::before {
            content: attr(data-label);
            color: var(--text-dim);
        }
    }
</style>
