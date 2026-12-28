<script lang="ts">
    // Alerts: what other tools sent and what Tumult read there, open and past,
    // with the run of Tumult each was noticed in, the test each leads to, and
    // how each connector is. The filters are in the address, so a filtered
    // list can be shared. The texts of an alert come from another tool and
    // stay text.
    import { goto } from '$app/navigation';
    import { page } from '$app/state';
    import {
        ALERTS_GUIDE_URL,
        ALERTS_OUTLINE_NOTE,
        ALERT_SOURCES,
        ALERT_STATES,
        CONNECT_GUIDE_URL,
        alertOpenText,
        alertmanagerConfig,
        connectorLines,
        connectorText,
        detectedText,
        notReadText,
        receiverText,
        sourceLabel,
        suggestionHref,
    } from '#lib/alerts.js';
    import { api, fmtAgo, fmtTs } from '#lib/api.js';
    import { draftOf } from '#lib/make-draft.js';
    import { errorText } from '#lib/manual.js';
    import { RANGES } from '#lib/ranges.js';
    import { onRow } from '#lib/rows.js';
    import type { Alert, AlertList, AlertState, ConnectorList, MeResponse } from '#lib/types.js';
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
    let connectors = $state<ConnectorList | null>(null);
    let connectorsError = $state<string | null>(null);
    let me = $state<MeResponse | null>(null);
    // The alert that a test is being made for, and why none was made.
    let making = $state<string | null>(null);
    let notMade = $state<{ id: string; why: string } | null>(null);
    const canMake = $derived(me ? !me.auth_required || (!!me.role && me.role !== 'viewer') : false);

    $effect(() => {
        api.connectors()
            .then((answer) => (connectors = answer))
            .catch((e) => (connectorsError = String(e)));
    });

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

    /** A connected tool brings alerts, so nobody has to set up Alertmanager. */
    const readsAlerts = $derived(
        (connectors?.connectors ?? []).some((connector) =>
            connector.feeds.some((feed) => feed.feed === 'alerts'),
        ),
    );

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
    sub="What your tools sent or Tumult read from them, the test runs they came during, and the tests they lead to"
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
    {#if connectorsError}
        <p class="receiver dim">The state of the connectors did not load: {connectorsError}</p>
    {:else if connectors?.file === 'not_taken'}
        <p class="receiver" data-testid="connectors-not-taken">
            Connectors <Badge kind="receiver" value="degraded" />
            <span class="dim">
                The connectors file breaks a rule, so no tool is read. The log of tumultd says which
                rule.
            </span>
        </p>
    {/if}
    {#each connectors?.connectors ?? [] as connector (connector.name)}
        <div class="receiver" data-testid="connector">
            Connector {connector.name}
            <Badge kind="receiver" value={connector.state} />
            <span class="dim">{connectorText(connector)}</span>
            {#each connectorLines(connector) as line (line)}
                <div class="dim">{line}</div>
            {/each}
        </div>
    {/each}
    {#if list.alerts.length === 0 && (filtered || readsAlerts || list.receiver.last_notice_ns !== null)}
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
                <a href={ALERTS_GUIDE_URL}>Receive alerts</a>. Tumult can also read the alerts in
                SigNoz, Grafana and Dynatrace by itself, see
                <a href={CONNECT_GUIDE_URL}>Connect Tumult to your tools</a>.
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
                        <th></th><th class="wide">Alert</th><th>State</th>
                        <th class="wide">Service</th><th>Started</th><th>From</th>
                        <th class="wide">During the run</th><th>Suggested test</th>
                    </tr>
                </thead>
                <tbody>
                    {#each list.alerts as alert (alert.id)}
                        {@const open = openId === alert.id}
                        {@const notRead = notReadText(alert)}
                        <tr class="clickable" onclick={onRow(() => toggle(alert))}>
                            <td class="mark">{open ? '▾' : '▸'}</td>
                            <td class="what wide">
                                <button
                                    class="row-button"
                                    aria-expanded={open}
                                    onclick={() => toggle(alert)}
                                >
                                    {alert.name}
                                </button>
                                {#if alert.summary}<div class="dim">{alert.summary}</div>{/if}
                            </td>
                            <td>
                                <Badge kind="alert" value={alert.state} />
                                {#if alert.severity}
                                    <Badge kind="alertlevel" value={alert.severity} />
                                {/if}
                            </td>
                            <td class="wide">
                                <span class="mono">{alert.service ?? 'service not named'}</span>
                                <div class="dim">in {alert.environment}</div>
                            </td>
                            <td title={fmtTs(alert.started_at_ns)}>
                                {fmtAgo(alert.started_at_ns)}
                                <div class="dim">{alertOpenText(alert)}</div>
                            </td>
                            <td>
                                {sourceLabel(alert.source)}
                                {#if alert.connector}
                                    <div class="dim">{alert.connector}</div>
                                {/if}
                            </td>
                            <td class="wide">
                                {#if alert.run}
                                    <a href="/experiments/{encodeURIComponent(alert.run.id)}">
                                        {alert.run.name ?? alert.run.id}
                                    </a>
                                    <div class="dim">
                                        {detectedText(alert.run.detected_after_ns)}
                                    </div>
                                {/if}
                            </td>
                            <td class="leads">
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
                                <td colspan={8}>
                                    <dl class="facts" data-testid="alert-detail">
                                        {#if notRead}
                                            <dt>Open or ended</dt>
                                            <dd data-testid="not-read">{notRead.why}</dd>
                                            <dt>What to do</dt>
                                            <dd>{notRead.toDo}</dd>
                                        {:else if alert.test?.can_make}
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
                                        {#if alert.connector !== null && alert.confirmed_ns !== null}
                                            <dt>Last found</dt>
                                            <dd>
                                                {fmtTs(alert.confirmed_ns)}, by the connector
                                                {alert.connector}
                                            </dd>
                                        {/if}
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
    /* Each column fits in the panel, so the suggested test is always on the
       screen: the names of other tools break where they must. */
    .wide {
        width: 16%;
        overflow-wrap: anywhere;
    }
    .leads .btn {
        white-space: nowrap;
    }
    /* With no room for the columns, each alert is a block of lines. */
    @media (max-width: 1200px) {
        table,
        tbody,
        td {
            display: block;
        }
        thead {
            display: none;
        }
        tr {
            display: flex;
            flex-wrap: wrap;
            gap: var(--space-2) var(--space-4);
            padding: var(--space-3) 0;
            border-bottom: var(--border-width-sm) solid var(--border);
        }
        table.data td {
            width: auto;
            padding: 0;
            border-bottom: none;
            overflow-wrap: anywhere;
        }
        td:empty {
            display: none;
        }
        .what {
            flex: 1 0 85%;
        }
        .leads,
        .detail-row > td {
            flex: 1 0 100%;
        }
        .detail-row {
            padding: 0;
        }
        table.data .detail-row > td {
            padding: var(--space-3);
        }
    }
    pre {
        overflow-x: auto;
        font-size: var(--font-size-xs);
    }
    .facts {
        display: grid;
        grid-template-columns: fit-content(40%) 1fr;
        gap: var(--space-1) var(--space-4);
        margin: 0;
        font-size: var(--font-size-xs);
    }
    .facts dt {
        color: var(--text-dim);
        overflow-wrap: anywhere;
    }
    .facts dd {
        margin: 0;
        overflow-wrap: anywhere;
    }
</style>
