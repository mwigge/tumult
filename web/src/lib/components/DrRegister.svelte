<script lang="ts">
    // The DR test register: per target, where it stands, its last DR test,
    // when the next one is due and why, the changes whose re-test a DR test
    // of it answers, the plan that covers it, and the RTO and RPO it is held
    // to against what its last test measured.
    import {
        PLANS_HREF,
        lastTestHref,
        localDay,
        retestText,
        rpoAlarm,
        rpoText,
        rtoAlarm,
        rtoText,
        stateLabel,
        verdictLabel,
    } from '#lib/dr.js';
    import type { DrTarget } from '#lib/types.js';
    import Badge from './Badge.svelte';
    import DrObjectiveCell from './DrObjectiveCell.svelte';

    let { targets }: { targets: DrTarget[] } = $props();

    const SOURCE: Record<DrTarget['interval_source'], string> = {
        plan: 'from its plan',
        function: 'from its function',
        default: 'by default',
    };
    const key = (target: DrTarget) => `${target.system}/${target.environment ?? '-'}`;
</script>

<table class="data">
    <caption class="sr-only">
        Due register: the last DR test of each target and when the next one is due
    </caption>
    <thead>
        <tr>
            <th scope="col">Target</th>
            <th scope="col">State</th>
            <th scope="col">Last test</th>
            <th scope="col">Next due</th>
            <th scope="col">Interval</th>
            <th scope="col">Plan</th>
            <th scope="col">RTO</th>
            <th scope="col">RPO</th>
        </tr>
    </thead>
    <tbody>
        {#each targets as target (key(target))}
            {const last = $derived(target.last_test)}
            <tr data-target={key(target)}>
                <th scope="row">
                    {target.system}
                    {#if target.environment}<span class="dim">· {target.environment}</span>{/if}
                </th>
                <td class="nowrap">
                    <Badge kind="dr" value={target.state} label={stateLabel(target.state)} />
                </td>
                <td class="last">
                    {#if last}
                        <a class="mono" href={lastTestHref(last)}>
                            {localDay(last.executed_at_ns)}
                        </a>
                        <Badge tone="neutral" label={last.origin} />
                        <Badge
                            kind="verdict"
                            value={last.verdict}
                            label={verdictLabel(last.verdict)}
                        />
                    {:else}
                        <span class="dim">no DR test yet</span>
                    {/if}
                </td>
                <td class="mono nowrap">
                    {target.next_due_at_ns === null ? 'test now' : localDay(target.next_due_at_ns)}
                    {#if target.retest}
                        <span class="line dim retest">{retestText(target.retest)}</span>
                    {/if}
                </td>
                <td class="nowrap">
                    <span class="line">every {target.interval_days} days</span>
                    <span class="line dim">{SOURCE[target.interval_source]}</span>
                </td>
                <td class="nowrap">
                    {#if target.plan}
                        <a href={PLANS_HREF}>due {localDay(target.plan.due_at_ns)}</a>
                    {:else}
                        <span class="dim">no plan</span>
                    {/if}
                </td>
                <td>
                    <DrObjectiveCell
                        measured={rtoText(target)}
                        target={target.rto_target_s}
                        alarm={rtoAlarm(target, target.rto_target_s)}
                    />
                </td>
                <td>
                    <DrObjectiveCell
                        measured={rpoText(target)}
                        target={target.rpo_target_s}
                        alarm={rpoAlarm(target, target.rpo_target_s)}
                    />
                </td>
            </tr>
        {/each}
    </tbody>
</table>

<style>
    /* Not the size of the global .dim: the size around it. */
    .dim {
        color: var(--text-faint);
        font-weight: var(--font-weight-normal);
        font-size: inherit;
    }
    .line {
        display: block;
    }
    /* The changes are words under a date, not a number. */
    .retest {
        font-family: var(--font-body);
    }
    /* The row header keeps the target on one line, which the global row
       header does not. */
    .last,
    .nowrap,
    table.data th[scope='row'] {
        white-space: nowrap;
    }
</style>
