<script lang="ts">
    import { page } from '$app/state';
    import { onMount } from 'svelte';
    import { ACTIVE_RUN_STATES, ApiError, api } from '#lib/api.js';
    import type {
        GameDayDetail,
        GameDayScoreboard as Scores,
        MeResponse,
        RunRow,
    } from '#lib/types.js';
    import AllowGameDay from '#lib/components/AllowGameDay.svelte';
    import Badge from '#lib/components/Badge.svelte';
    import GameDayDay from '#lib/components/GameDayDay.svelte';
    import GameDayScoreboard from '#lib/components/GameDayScoreboard.svelte';
    import StatusBadge from '#lib/components/StatusBadge.svelte';
    import PageHeader from '#lib/components/PageHeader.svelte';
    import Panel from '#lib/components/Panel.svelte';
    import State from '#lib/components/State.svelte';

    const id = $derived(page.params.id ?? '');

    let me = $state<MeResponse | null>(null);
    let day = $state<GameDayDetail | null>(null);
    let error = $state<string | null>(null);
    // The scores of the campaigns; `null` until it loads or when it cannot.
    let scoreboard = $state<Scores | null>(null);

    // The newest campaign of this gameday and its child runs.
    let campaign = $state<RunRow | null>(null);
    let children = $state<RunRow[]>([]);
    let launchError = $state<string | null>(null);
    let launching = $state(false);
    // The environment the campaign runs in, typed as on New run.
    let environment = $state('');
    // Polls the campaign at once; the effect below sets it while the page is open.
    let follow: (() => void) | null = null;

    const canRun = $derived(
        me ? !me.auth_required || (me.authenticated && !!me.role && me.role !== 'viewer') : false,
    );
    const campaignActive = $derived(campaign !== null && ACTIVE_RUN_STATES.has(campaign.state));
    const passedCount = $derived(children.filter((c) => c.state === 'passed').length);

    onMount(() => {
        api.me()
            .then((m) => (me = m))
            .catch(() => (me = null));
    });

    // Load the plan once; poll the newest campaign every 3s while it is
    // active (and for one grace poll after the last child flips terminal).
    $effect(() => {
        const gamedayId = id;
        let cancelled = false;
        let timer: ReturnType<typeof setTimeout> | null = null;
        day = null;
        campaign = null;
        children = [];
        scoreboard = null;
        environment = '';
        let polled = false;

        // Once both are read, and only a field that nobody typed in: where the
        // last campaign ran, else what the daemon suggests.
        function fillIn() {
            if (cancelled || filled || !day || !polled) return;
            filled = true;
            if (environment) return;
            const last = campaign?.params_json?.env;
            environment = typeof last === 'string' ? last : (day.suggested_environment ?? '');
        }
        let filled = false;

        async function score() {
            try {
                const board = await api.gamedayScoreboard(gamedayId);
                // A daemon before the scores answers without them.
                if (!cancelled) scoreboard = Array.isArray(board.campaigns) ? board : null;
            } catch {
                // The score is best-effort; the plan and the campaign stay.
            }
        }

        async function load() {
            try {
                day = await api.gameday(gamedayId);
                fillIn();
            } catch (e) {
                if (!cancelled) error = String(e);
            }
        }

        async function poll() {
            try {
                const r = await api.gamedayCampaigns(gamedayId);
                if (cancelled) return;
                const mine = r.runs
                    .filter((run) => !run.gameday_id)
                    .sort((a, b) => b.queued_at_ns - a.queued_at_ns);
                campaign = mine[0] ?? null;
                polled = true;
                fillIn();
                if (campaign) {
                    const kids = await api.campaignRuns(campaign.id);
                    if (cancelled) return;
                    // The runs list is newest-first; steps map to children in fire order.
                    children = kids.runs.sort((a, b) => a.queued_at_ns - b.queued_at_ns);
                }
            } catch {
                // Campaign progress is best-effort; the plan above stays.
                polled = true;
                fillIn();
            }
            // A campaign that just ended has a new score.
            if (!cancelled && (!campaign || !ACTIVE_RUN_STATES.has(campaign.state))) void score();
            if (!cancelled && campaign && ACTIVE_RUN_STATES.has(campaign.state)) {
                // One pending tick at most, also when a launch started a poll of its own.
                if (timer) clearTimeout(timer);
                timer = setTimeout(poll, 3000);
            }
        }

        follow = () => void poll();
        void load();
        void poll();
        return () => {
            cancelled = true;
            follow = null;
            if (timer) clearTimeout(timer);
        };
    });

    async function launch() {
        const env = environment.trim();
        if (launching || !env) return;
        launching = true;
        launchError = null;
        try {
            const started = await api.startCampaign(id, env);
            campaign = (await api.run(started.run_id)).run;
            children = [];
            follow?.();
        } catch (e) {
            launchError =
                e instanceof ApiError && e.status === 403
                    ? `Not allowed to run in ${env}: ${e.message}`
                    : String(e);
        } finally {
            launching = false;
        }
    }
</script>

<PageHeader
    title={day ? day.title : 'GameDay'}
    back={{ href: '/gamedays', label: 'gamedays' }}
    sub={day
        ? `${day.experiments.length} experiments · pass threshold ${day.scoring.pass_threshold} · MTTR target ${day.scoring.mttr_target_s}s for a run with no RTO target`
        : undefined}
/>
{#if error && !day}
    <State kind="error" panel>{error}</State>
{:else if !day}
    <State kind="loading" height={200} />
{:else}
    {#if day.description}
        <p class="desc">{day.description}</p>
    {/if}
    {#if day.tags.length > 0}
        <p class="tags">
            {#each day.tags as tag (tag)}<Badge tone="neutral" label={tag} />{/each}
        </p>
    {/if}

    {#if day.plan}
        <GameDayDay plan={day.plan} />
    {/if}
    {#if scoreboard}
        <GameDayScoreboard board={scoreboard} />
    {/if}

    <Panel title="Campaign steps" style="margin-bottom: var(--space-4)" scroll>
        <table class="data">
            <thead>
                <tr>
                    <th>#</th><th>Experiment</th><th>Compliance maps</th>{#if campaign}<th>
                            Run
                        </th>{/if}
                </tr>
            </thead>
            <tbody>
                <!-- A step is its place in the campaign: one experiment can run twice. -->
                {#each day.experiments as step, i (i)}
                    {const child = $derived(children[i])}
                    <tr>
                        <td class="mono" style="color: var(--text-faint)">{i + 1}</td>
                        <td>{step.name ?? step.path}</td>
                        <td>
                            {#if step.compliance_maps.length > 0}
                                {step.compliance_maps.join(', ')}
                            {:else}
                                <span style="color: var(--text-faint)">—</span>
                            {/if}
                        </td>
                        {#if campaign}
                            <td>
                                {#if child}
                                    <a href="/runs/{child.id}">
                                        <StatusBadge status={child.state} />
                                    </a>
                                {:else}
                                    <span style="color: var(--text-faint)">waiting</span>
                                {/if}
                            </td>
                        {/if}
                    </tr>
                {/each}
            </tbody>
        </table>
    </Panel>

    {#if day.regulatory}
        <Panel
            title={`Regulatory mapping — ${day.regulatory.frameworks.join(', ')}`}
            style="margin-bottom: var(--space-4)"
            scroll
        >
            <table class="data">
                <thead>
                    <tr><th>Requirement</th><th>Description</th><th>Evidence</th></tr>
                </thead>
                <tbody>
                    {#each day.regulatory.requirements as req (req.id)}
                        <tr><td>{req.id}</td><td>{req.description}</td><td>{req.evidence}</td></tr>
                    {/each}
                </tbody>
            </table>
        </Panel>
    {/if}

    <Panel title="Run GameDay">
        {#if campaign}
            <div class="campaign">
                Campaign <a href="/runs/{campaign.id}" class="mono">{campaign.id.slice(0, 8)}</a>
                <StatusBadge status={campaign.state} />
                <!-- Every step of the plan counts: a step still waiting has no run yet. -->
                · {passedCount}/{day.experiments.length} steps passed
            </div>
        {/if}
        {#if !canRun}
            <div class="hint">Launching campaigns requires the operator role or above.</div>
        {:else}
            <div class="params">
                <label>
                    Environment<input
                        type="text"
                        bind:value={environment}
                        placeholder="such as dev"
                    />
                </label>
            </div>
            <AllowGameDay steps={day.experiments} env={environment.trim()} />
            <button
                class="primary"
                onclick={launch}
                disabled={launching || campaignActive || !environment.trim()}
            >
                {launching ? 'Starting…' : campaignActive ? 'Campaign running' : 'Run GameDay'}
            </button>
            <div class="hint">
                {environment.trim()
                    ? `The campaign runs in ${environment.trim()}.`
                    : 'Enter the environment the campaign runs in.'}
            </div>
            {#if launchError}<State kind="error" style="margin-top: var(--space-3)">
                    {launchError}
                </State>{/if}
        {/if}
    </Panel>
{/if}

<style>
    .desc {
        color: var(--text-dim);
        font-size: var(--font-size-md);
        margin: 0 0 var(--space-3);
    }
    .tags {
        display: flex;
        gap: var(--space-2);
        margin: 0 0 var(--space-4);
    }
    .campaign {
        margin-bottom: var(--space-3);
        font-size: var(--font-size-md);
        display: flex;
        align-items: center;
        gap: var(--space-2);
    }
    .params {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
        gap: var(--space-3) var(--space-5);
    }
    .params input {
        width: 100%;
    }
</style>
