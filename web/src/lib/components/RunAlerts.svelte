<script lang="ts">
    // What the monitoring of a team said while a run of Tumult went on: the
    // alerts on the service of the run after its fault, and the time to
    // detect. The service and the time link them, which is no proof of the
    // cause, and no finding. With no receiver there is nothing to say.
    import { detectedText, firstAlert, sourceLabel } from '#lib/alerts.js';
    import { api, fmtDuration, fmtTs } from '#lib/api.js';
    import type { AlertList } from '#lib/types.js';
    import Badge from './Badge.svelte';
    import Panel from './Panel.svelte';
    import State from './State.svelte';

    let { run }: { run: string } = $props();

    let list = $state<AlertList | null>(null);
    let error = $state<string | null>(null);

    $effect(() => {
        const asked = run;
        let cancelled = false;
        list = null;
        error = null;
        api.alerts({ run: asked })
            .then((answer) => !cancelled && (list = answer))
            .catch((e) => !cancelled && (error = String(e)));
        return () => {
            cancelled = true;
        };
    });

    const alerts = $derived(list?.alerts ?? []);
    const first = $derived(firstAlert(alerts));
    const receives = $derived((list?.receiver?.state ?? 'off') !== 'off');
</script>

{#if error}
    <State kind="error" panel style="margin-bottom: var(--space-4)">
        Failed to load the alerts of this run: {error}
    </State>
{:else if first?.run}
    <Panel title="Detection" style="margin-bottom: var(--space-4)" data-testid="run-alerts" scroll>
        <p class="lead" data-testid="time-to-detect">
            Time to detect: <b>{fmtDuration(first.run.detected_after_ns)}</b>. This alert is on the
            same service and came after the fault. Check that it is about it.
        </p>
        <table class="data" aria-label="Alerts during this run">
            <thead>
                <tr>
                    <th>Alert</th><th>Severity</th><th>Started</th><th>Detection</th><th>From</th>
                </tr>
            </thead>
            <tbody>
                {#each alerts as alert (alert.id)}
                    <tr>
                        <td>{alert.name}</td>
                        <td>
                            {#if alert.severity}
                                <Badge kind="alertlevel" value={alert.severity} />
                            {/if}
                        </td>
                        <td class="mono">{fmtTs(alert.started_at_ns)}</td>
                        <td>{alert.run ? detectedText(alert.run.detected_after_ns) : ''}</td>
                        <td>
                            {sourceLabel(alert.source)}
                            {#if alert.connector}
                                <div class="dim">{alert.connector}</div>
                            {/if}
                        </td>
                    </tr>
                {/each}
            </tbody>
        </table>
    </Panel>
{:else if receives}
    <Panel title="Detection" style="margin-bottom: var(--space-4)" data-testid="run-alerts">
        <State kind="empty" action={{ href: '/alerts', label: 'See all alerts' }}>
            No alert on the service of this run came after its fault. If you expected one, check the
            alert rule.
        </State>
    </Panel>
{/if}

<style>
    .lead {
        margin: 0 0 var(--space-3);
        font-size: var(--font-size-sm);
    }
</style>
