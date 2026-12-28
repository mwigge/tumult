<script lang="ts">
    // Alerts: what Alertmanager and Grafana sent, open and past, with the run
    // of Tumult each was noticed in. The filters are in the address, so a
    // filtered list can be shared. The texts of an alert come from another
    // tool and stay text.
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import {
        ALERTS_GUIDE_URL,
        ALERTS_OUTLINE_NOTE,
        ALERT_SOURCES,
        ALERT_STATES,
        alertLasted,
        alertState,
        alertmanagerConfig,
        detectedText,
        receiverText,
        sourceLabel,
        suggestionHref,
    } from '#lib/alerts.js';
    import { api, fmtAgo, fmtTs } from '#lib/api.js';
    import { draftOf } from '#lib/make-draft.js';
    import { errorText } from '#lib/manual.js';
    import { RANGES } from '#lib/ranges.js';
    import { onRow } from '#lib/rows.js';
    import type { Alert, AlertList, AlertState, MeResponse } from '#lib/types.js';
    import { oneOf, withParam } from '#lib/tabs.js';
    import { webLink } from '#lib/web-link.js';
    import Badge from '#lib/components/Badge.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import RangeSwitch from '#lib/components/RangeSwitch.svelte';
    import Segmented from '#lib/components/Segmented.svelte';
    import State from '#lib/components/State.svelte';

    const valuesOf = <T extends string>(options: readonly { value: T }[]) =>
        options.map((option) => option.value);
    const params = $derived(page.url.searchParams);
    const shown = $derived(oneOf(params, 'state', valuesOf(ALERT_STATES)));
    const source = $derived(oneOf(params, 'source', valuesOf(ALERT_SOURCES)));
    const range = $derived(params.get('range') ?? '7d');
    const service = $derived(params.get('service') ?? '');
    const environment = $derived(params.get('environment') ?? '');
    const filtered = $derived(
        ['state', 'source', 'range', 'service', 'environment'].some((name) => params.has(name)),
    );

    let list = $state<AlertList | null>(null);
    let error = $state<string | null>(null);
    let openId = $state<string | null>(null);
    let me = $state<MeResponse | null>(null);
    // The alert that a test is being made for, and why none was made.
    let making = $state<string | null>(null);
    let notMade = $state<{ id: string; why: string } | null>(null);
    const canMake = $derived(me ? !me.auth_required || (!!me.role && me.role !== 'viewer') : false);

    $effect(() => {
        api.me()
            .then((answer) => (me = answer))
            .catch(() => (me = null));
    });

    $effect(() => {
        const query = {
            state: shown === 'all' ? undefined : (shown as AlertState),
            source: source === 'all' ? undefined : (source as Alert['source']),
            range,
            service,
            environment,
        };
        let cancelled = false;
        list = null;
        error = null;
        api.alerts(query)
            .then((answer) => !cancelled && (list = answer))
            .catch((e) => !cancelled && (error = String(e)));
        return () => {
            cancelled = true;
        };
    });

    /** Put the filter `name` in the address, or take it out when it is empty. */
    function filter(name: string, value: string) {
        void goto(withParam(params, name, value === 'all' ? null : value || null), {
            replace: true,
            reset: false,
        });
    }

    /** One click from an alert to the draft of the test that repeats it. */
    async function makeTest(alert: Alert, candidate: string) {
        if (making) return;
        making = alert.id;
        notMade = null;
        try {
            await goto(await draftOf(candidate));
        } catch (e) {
            notMade = { id: alert.id, why: errorText(e) };
        } finally {
            making = null;
        }
    }

    const toggle = (alert: Alert) => (openId = openId === alert.id ? null : alert.id);
    const links = (alert: Alert): [string, string][] =>
        [
            ['Rule in the source', webLink(alert.sent?.source_url)],
            ['Runbook', webLink(alert.sent?.runbook_url)],
        ].filter((entry): entry is [string, string] => entry[1] !== null);
</script>

<PageHeader
    title="Alerts"
    sub="What Alertmanager and Grafana sent, the test runs they came during, and the tests they lead to"
/>

<div class="filters">
    <Segmented
        label="state of the alerts"
        options={ALERT_STATES}
        value={shown}
        onchange={(value) => filter('state', value)}
    />
    <Segmented
        label="source of the alerts"
        options={ALERT_SOURCES}
        value={source}
        onchange={(value) => filter('source', value)}
    />
    <RangeSwitch value={range} ranges={RANGES} onchange={(value) => filter('range', value)} />
    <input
        type="search"
        aria-label="Service"
        placeholder="service"
        value={service}
        onchange={(event) => filter('service', event.currentTarget.value.trim())}
    />
    <input
        type="search"
        aria-label="Environment"
        placeholder="environment"
        value={environment}
        onchange={(event) => filter('environment', event.currentTarget.value.trim())}
    />
</div>

{#if error}
    <State kind="error" panel>Failed to load the alerts: {error}</State>
{:else if !list}
    <State kind="loading" height={240} />
{:else}
    <p class="receiver" data-testid="alert-receiver">
        Receiver <Badge kind="receiver" value={list.receiver.state} />
        <span class="dim">{receiverText(list.receiver)}</span>
    </p>
    {#if list.alerts.length === 0 && (filtered || list.receiver.last_notice_ns !== null)}
        <State kind="empty" panel action={{ href: '/alerts', label: 'Clear the filters' }}>
            No alert started in this time that fits the filters, and none of them is open.
        </State>
    {:else if list.alerts.length === 0}
        <Panel title="Connect Alertmanager" data-testid="connect-alerts">
            <ol>
                <li>
                    On the page <a href="/users">Users</a>, an admin makes a token of the kind
                    alerts for one environment.
                </li>
                <li>
                    Save the token in the file <code>/etc/alertmanager/tumult-token</code> on the machine
                    of Alertmanager.
                </li>
                <li>Add these lines to <code>alertmanager.yml</code>, and reload it.</li>
            </ol>
            <pre class="mono" data-testid="alertmanager-config">{alertmanagerConfig(
                    page.url.origin,
                )}</pre>
            <p class="dim">
                For Grafana, and for what Tumult does with an alert, see
                <a href={ALERTS_GUIDE_URL}>Receive alerts</a>.
            </p>
        </Panel>
    {:else}
        {#if list.view === 'outline'}
            <p class="dim" data-testid="alerts-outline-note">{ALERTS_OUTLINE_NOTE}</p>
        {/if}
        <Panel title={`Alerts (${list.count}${list.truncated ? ', and more' : ''})`} scroll>
            <table class="data">
                <thead>
                    <tr>
                        <th></th><th>Alert</th><th>State</th><th>Severity</th><th>Service</th>
                        <th>Environment</th><th>Started</th><th>Lasted</th><th>From</th>
                        <th>During the run</th><th>Suggested test</th>
                    </tr>
                </thead>
                <tbody>
                    {#each list.alerts as alert (alert.id)}
                        {@const open = openId === alert.id}
                        <tr class="clickable" onclick={onRow(() => toggle(alert))}>
                            <td class="mark">{open ? '▾' : '▸'}</td>
                            <td>
                                <button
                                    class="row-button"
                                    aria-expanded={open}
                                    onclick={() => toggle(alert)}
                                >
                                    {alert.name}
                                </button>
                                {#if alert.summary}<div class="dim">{alert.summary}</div>{/if}
                            </td>
                            <td><Badge kind="alert" value={alertState(alert)} /></td>
                            <td>
                                {#if alert.severity}
                                    <Badge kind="alertlevel" value={alert.severity} />
                                {/if}
                            </td>
                            <td class="mono">{alert.service ?? 'not named'}</td>
                            <td class="mono">{alert.environment}</td>
                            <td title={fmtTs(alert.started_at_ns)}>
                                {fmtAgo(alert.started_at_ns)}
                            </td>
                            <td class="mono">{alertLasted(alert) ?? 'still open'}</td>
                            <td>{sourceLabel(alert.source)}</td>
                            <td>
                                {#if alert.run}
                                    <a href="/experiments/{encodeURIComponent(alert.run.id)}">
                                        {alert.run.name ?? alert.run.id}
                                    </a>
                                    <div class="dim">
                                        {detectedText(alert.run.detected_after_ns)}
                                    </div>
                                {/if}
                            </td>
                            <td>
                                {#if alert.test?.can_make}
                                    {@const test = alert.test}
                                    {#if canMake}
                                        <button
                                            class="btn"
                                            disabled={making !== null}
                                            title="The test {test.does}"
                                            onclick={(event) => {
                                                event.stopPropagation();
                                                void makeTest(alert, test.candidate);
                                            }}
                                        >
                                            {making === alert.id ? 'Making it…' : 'Make this test'}
                                        </button>
                                    {/if}
                                    <a href={suggestionHref(test.suggestion)}>why</a>
                                {:else if alert.test}
                                    <span class="dim">
                                        {alert.test.put_away ? 'put away' : 'none, see why'}
                                    </span>
                                {/if}
                                {#if notMade?.id === alert.id}
                                    <State kind="error">{notMade.why}</State>
                                {/if}
                            </td>
                        </tr>
                        {#if open}
                            <tr class="detail-row">
                                <td colspan={11}>
                                    <dl class="facts" data-testid="alert-detail">
                                        {#if alert.test?.can_make}
                                            <dt>Suggested test</dt>
                                            <dd>
                                                The test {alert.test.does}. It repeats the symptom,
                                                not the cause.
                                                <a href={suggestionHref(alert.test.suggestion)}>
                                                    See the suggestion
                                                </a>
                                            </dd>
                                        {:else if alert.test}
                                            <dt>No test, why</dt>
                                            <dd data-testid="no-test">
                                                {alert.test.why_not}
                                                {#if alert.test.put_away}
                                                    {alert.test.put_away.actor}: {alert.test
                                                        .put_away.reason}
                                                {/if}
                                            </dd>
                                            <dt>What to do</dt>
                                            <dd>{alert.test.what_to_do}</dd>
                                        {/if}
                                        <dt>First notice</dt>
                                        <dd>{fmtTs(alert.first_seen_ns)}</dd>
                                        <dt>Last notice</dt>
                                        <dd>
                                            {fmtTs(alert.last_seen_ns)}, {alert.notices} in all
                                        </dd>
                                        {#if alert.sent?.description}
                                            <dt>Description</dt>
                                            <dd>{alert.sent.description}</dd>
                                        {/if}
                                        {#each Object.entries(alert.sent?.labels ?? {}) as [name, value] (name)}
                                            <dt class="mono">{name}</dt>
                                            <dd class="mono">{value}</dd>
                                        {/each}
                                        {#each links(alert) as [label, href] (label)}
                                            <dt>{label}</dt>
                                            <dd><a {href} rel="noreferrer noopener">{href}</a></dd>
                                        {/each}
                                    </dl>
                                </td>
                            </tr>
                        {/if}
                    {/each}
                </tbody>
            </table>
        </Panel>
    {/if}
{/if}

<style>
    .filters {
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-3);
        align-items: center;
        margin-bottom: var(--space-4);
    }
    .receiver {
        margin: 0 0 var(--space-4);
        font-size: var(--font-size-xs);
    }
    .dim {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    .mark {
        color: var(--text-faint);
    }
    pre {
        overflow-x: auto;
        font-size: var(--font-size-xs);
    }
    .facts {
        display: grid;
        grid-template-columns: max-content 1fr;
        gap: var(--space-1) var(--space-4);
        margin: 0;
        font-size: var(--font-size-xs);
    }
    .facts dt {
        color: var(--text-dim);
    }
    .facts dd {
        margin: 0;
        overflow-wrap: anywhere;
    }
</style>
