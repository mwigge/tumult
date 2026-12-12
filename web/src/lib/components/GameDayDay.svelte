<script lang="ts">
    // The plan of the day of a GameDay: when and where, the medal the teams
    // aim for, who plays and does what, and the agenda in clock time.
    import { MEDAL_ICON, agendaTime, whenText } from '#lib/gameday.js';
    import type { DayPlan } from '#lib/types.js';
    import Panel from './Panel.svelte';

    let { plan }: { plan: DayPlan } = $props();
</script>

<Panel title="The day" style="margin-bottom: var(--space-4)">
    <div class="day" data-testid="gameday-day">
        <dl class="facts">
            {#if plan.starts_at}
                <div>
                    <dt>When</dt>
                    <dd>{whenText(plan.starts_at, plan.duration_min)}</dd>
                </div>
            {:else if plan.duration_min}
                <div>
                    <dt>Length</dt>
                    <dd>{plan.duration_min} min</dd>
                </div>
            {/if}
            {#if plan.location}
                <div>
                    <dt>Where</dt>
                    <dd>{plan.location}</dd>
                </div>
            {/if}
            {#if plan.aim}
                <div>
                    <dt>Aiming for</dt>
                    <dd><span aria-hidden="true">{MEDAL_ICON[plan.aim]}</span> {plan.aim}</dd>
                </div>
            {/if}
            {#if plan.teams.length > 0}
                <div>
                    <dt>Teams</dt>
                    <dd>{plan.teams.join(' vs ')}</dd>
                </div>
            {/if}
            {#if plan.roles.length > 0}
                <div>
                    <dt>Roles</dt>
                    <dd>
                        <ul class="roles">
                            {#each plan.roles as r, i (i)}
                                <li><span class="dim">{r.role}</span> {r.who}</li>
                            {/each}
                        </ul>
                    </dd>
                </div>
            {/if}
        </dl>
        {#if plan.agenda.length > 0}
            <ol class="agenda" aria-label="Agenda">
                {#each plan.agenda as item, i (i)}
                    <li>
                        <span class="mono at">{agendaTime(plan.starts_at, item.at_min)}</span>
                        {item.title}
                    </li>
                {/each}
            </ol>
        {/if}
    </div>
</Panel>

<style>
    .day {
        display: grid;
        grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
        gap: var(--space-5);
    }
    .facts {
        margin: 0;
        display: flex;
        flex-direction: column;
        gap: var(--space-2);
    }
    .facts div {
        display: grid;
        grid-template-columns: 90px 1fr;
        gap: var(--space-3);
    }
    dt {
        color: var(--text-dim);
        font-size: var(--font-size-xs);
    }
    dd {
        margin: 0;
    }
    .roles {
        list-style: none;
        margin: 0;
        padding: 0;
    }
    .agenda {
        list-style: none;
        margin: 0;
        padding: 0;
        display: flex;
        flex-direction: column;
        gap: var(--space-2);
        border-left: var(--border-width-md) solid var(--accent);
        padding-left: var(--space-3);
    }
    .at {
        display: inline-block;
        min-width: var(--space-15);
        color: var(--text-dim);
    }
</style>
