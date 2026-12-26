<script lang="ts">
    // Plan a GameDay in four steps: the day and its goal, the experiments
    // to play, the targets they are scored against, and what there is to
    // win. The form writes the GameDay as TOON and registers it with the
    // experiments it picked. A run sheet says how to hold the day; it is
    // guidance and is not saved. The raw TOON stays as an advanced option.
    import { onMount } from 'svelte';
    import { page } from '$app/state';
    import { api } from '#lib/api.js';
    import { DEFAULT_TIERS, MEDAL_ICON, fmtScore } from '#lib/gameday.js';
    import {
        DEFAULT_AGENDA,
        DEFAULT_ROLES,
        hasSteadyState,
        PLAN_DEFAULTS,
        type PlanAgendaItem,
        type PlanRole,
        rfc3339,
        type GameDayPlan,
        type PlanStep,
        planProblems,
        planToon,
        stepPath,
        stepsOfLink,
    } from '#lib/gameday-plan.js';
    import type { GameDayBoard, RegistryEntry } from '#lib/types.js';
    import Panel from './Panel.svelte';
    import State from './State.svelte';

    let {
        board,
        onregistered,
    }: {
        /** The medals and achievements to show; `null` when the daemon has no scores. */
        board: GameDayBoard | null;
        /** Called with the id of the GameDay once it is registered. */
        onregistered: (id: string) => void;
    } = $props();

    let definitions = $state<RegistryEntry[] | null>(null);
    let loadError = $state<string | null>(null);

    let title = $state('');
    let description = $state('');
    let tags = $state('gameday');
    let steps = $state<PlanStep[]>([]);
    let passThreshold = $state<number>(PLAN_DEFAULTS.passThreshold);
    let mttrTargetS = $state<number>(PLAN_DEFAULTS.mttrTargetS);
    let recoveryRequired = $state<boolean>(PLAN_DEFAULTS.recoveryRequired);
    let pick = $state('');
    // Whether each picked experiment can show a recovery, by registry id.
    let recovers = $state<Record<string, boolean>>({});

    // The frame of the day. The start is the value of a datetime-local field.
    let startLocal = $state('');
    let durationMin = $state<number | null>(PLAN_DEFAULTS.durationMin);
    let location = $state('');
    let aim = $state<string>(PLAN_DEFAULTS.aim);
    let teams = $state('');
    let roles = $state<PlanRole[]>(DEFAULT_ROLES.map((role) => ({ role, who: '' })));
    let agenda = $state<PlanAgendaItem[]>(DEFAULT_AGENDA.map((item) => ({ ...item })));

    let registering = $state(false);
    let registerError = $state<string | null>(null);

    // The advanced path: the GameDay and its experiments as text.
    let advanced = $state(false);
    let rawToon = $state('');
    let rawExperiments = $state('');

    const plan: GameDayPlan = $derived({
        title,
        description,
        tags,
        steps,
        passThreshold,
        mttrTargetS,
        recoveryRequired,
        day: {
            startsAt: rfc3339(startLocal),
            durationMin,
            location,
            aim,
            teams,
            roles,
            agenda,
        },
    });
    const problems = $derived(planProblems(plan));
    const toon = $derived(planToon(plan));

    onMount(() => {
        api.registry()
            .then((r) => {
                definitions = r.definitions;
                // A draft of a GameDay links here with its experiments.
                steps = stepsOfLink(page.url.searchParams, r.definitions);
            })
            .catch((e) => (loadError = String(e)));
    });

    // Ask once for each experiment that is picked, also by a link. When it can
    // not be read its step has no word; registering it says why.
    $effect(() => {
        for (const { registryId } of steps) {
            if (registryId in asked) continue;
            asked[registryId] = true;
            api.registryDefinition(registryId)
                .then((r) => {
                    recovers[registryId] = hasSteadyState(r.definition.definition_toon);
                })
                .catch(() => delete asked[registryId]);
        }
    });
    const asked: Record<string, true> = {};

    function addStep() {
        const def = definitions?.find((d) => d.id === pick);
        if (!def) return;
        steps = [...steps, { registryId: def.id, name: def.name, complianceMaps: '' }];
        pick = '';
    }

    function move(index: number, by: number) {
        const next = [...steps];
        const [step] = next.splice(index, 1);
        next.splice(index + by, 0, step);
        steps = next;
    }

    function remove(index: number) {
        steps = steps.filter((_, i) => i !== index);
    }

    async function register() {
        if (registering) return;
        registering = true;
        registerError = null;
        try {
            let text: string;
            let map: Record<string, string>;
            if (advanced) {
                text = rawToon;
                try {
                    map = rawExperiments.trim() === '' ? {} : JSON.parse(rawExperiments);
                } catch {
                    throw new Error(
                        'experiments must be a JSON object, e.g. {"pg-pause.toon": "title: …"}',
                    );
                }
            } else {
                text = toon;
                // Each step brings the TOON of its experiment, under its own file name.
                const sources = await Promise.all(
                    steps.map((s) => api.registryDefinition(s.registryId)),
                );
                map = Object.fromEntries(
                    steps.map((s, i) => [
                        stepPath(i, s.name),
                        sources[i].definition.definition_toon,
                    ]),
                );
            }
            const r = await api.validateGameday(text, map);
            onregistered(r.gameday_registry_id);
        } catch (e) {
            registerError = String(e);
        } finally {
            registering = false;
        }
    }
</script>

<Panel title="Plan a GameDay" style="margin-bottom: var(--space-4)">
    <p class="intro">
        A GameDay is a planned session where teams break things on purpose, see how their systems
        and people cope, and score it. Plan it in five steps, then hold the day with the run sheet
        below.
    </p>

    <form
        onsubmit={(e) => {
            e.preventDefault();
            register();
        }}
    >
        {#if !advanced}
            <fieldset>
                <legend><span class="num">1</span> The day and its goal</legend>
                <label>
                    Title<input type="text" bind:value={title} placeholder="Q1 checkout drill" />
                </label>
                <label>
                    Goal of the day
                    <textarea
                        rows="2"
                        bind:value={description}
                        placeholder="Can checkout take orders while the queue is down?"></textarea>
                </label>
                <label>
                    Tags, comma separated<input
                        type="text"
                        bind:value={tags}
                        placeholder="gameday, payments"
                    />
                </label>
            </fieldset>

            <fieldset>
                <legend><span class="num">2</span> The experiments to play, in order</legend>
                {#if loadError}
                    <State kind="error">Failed to load the experiments: {loadError}</State>
                {:else if !definitions}
                    <State kind="loading" height={60} />
                {:else if definitions.length === 0}
                    <State kind="empty">
                        There is no experiment to pick yet. Write one, or open your own file, on
                        <a href="/author">Author</a> first.
                    </State>
                {:else}
                    <div class="pick">
                        <label>
                            Experiment
                            <select bind:value={pick}>
                                <option value="">Choose an experiment…</option>
                                {#each definitions as d (d.id)}
                                    <option value={d.id}>{d.name}</option>
                                {/each}
                            </select>
                        </label>
                        <button type="button" onclick={addStep} disabled={!pick}>Add step</button>
                    </div>
                {/if}
                {#if steps.length > 0}
                    <ol class="steps" data-testid="plan-steps">
                        {#each steps as step, i (i)}
                            <li>
                                <span class="step-name">
                                    {step.name}
                                    {#if recovers[step.registryId] === false}
                                        <span class="hint" data-testid="step-no-recovery">
                                            It has no steady state, so it can not show a recovery.
                                            The recovery score leaves it out.
                                        </span>
                                    {/if}
                                </span>
                                <label class="maps">
                                    Requirements it covers<input
                                        type="text"
                                        bind:value={step.complianceMaps}
                                        placeholder="Art. 25, Art. 11"
                                    />
                                </label>
                                <span class="moves">
                                    <button
                                        type="button"
                                        aria-label="Move {step.name} up"
                                        disabled={i === 0}
                                        onclick={() => move(i, -1)}
                                    >
                                        ↑
                                    </button>
                                    <button
                                        type="button"
                                        aria-label="Move {step.name} down"
                                        disabled={i === steps.length - 1}
                                        onclick={() => move(i, 1)}
                                    >
                                        ↓
                                    </button>
                                    <button
                                        type="button"
                                        aria-label="Remove {step.name}"
                                        onclick={() => remove(i)}
                                    >
                                        ✕
                                    </button>
                                </span>
                            </li>
                        {/each}
                    </ol>
                {/if}
                <p class="hint">
                    Each step scores for the team that owns its experiment in the org file. Mix
                    teams to make it a contest.
                </p>
            </fieldset>

            <fieldset>
                <legend><span class="num">3</span> The targets</legend>
                <div class="targets">
                    <label>
                        Pass threshold (share of steps that must pass)<input
                            type="number"
                            min="0"
                            max="1"
                            step="0.05"
                            bind:value={passThreshold}
                        />
                    </label>
                    <label>
                        Recovery target in seconds<input
                            type="number"
                            min="1"
                            step="1"
                            bind:value={mttrTargetS}
                        />
                    </label>
                    <label class="check">
                        <input type="checkbox" bind:checked={recoveryRequired} /> Every step must show
                        a recovery
                    </label>
                </div>
                <p class="hint">
                    The campaign passes when {Math.round(passThreshold * 100)}% of its steps pass. A
                    step must be back within {mttrTargetS} s unless its experiment sets its own RTO target.
                    {recoveryRequired
                        ? 'A step that saw no outage counts as a recovery that failed, also when the step passed.'
                        : 'A step that measured no recovery is left out of the recovery score.'}
                </p>
            </fieldset>

            <fieldset>
                <legend><span class="num">4</span> What there is to win</legend>
                <ul class="medals" data-testid="plan-medals">
                    {#each board?.tiers ?? DEFAULT_TIERS as t (t.tier)}
                        <li>
                            <span class="medal" aria-hidden="true">{MEDAL_ICON[t.tier]}</span>
                            <strong>{t.tier}</strong> from {fmtScore(t.from)}
                        </li>
                    {/each}
                </ul>
                <p class="hint">
                    The score weighs the pass rate 30%, recovery in time 25%, holding under load 25%
                    and the requirements covered 20%. Gold is the bar of a GameDay.
                </p>
                {#if board?.achievements?.length}
                    <ul class="achievements" data-testid="plan-achievements">
                        {#each board.achievements as a (a.id)}
                            <li>
                                <span aria-hidden="true">🏆</span> <strong>{a.title}</strong>: {a.how}
                            </li>
                        {/each}
                    </ul>
                {/if}
            </fieldset>

            <fieldset>
                <legend><span class="num">5</span> The frame of the day</legend>
                <div class="targets">
                    <label>Starts<input type="datetime-local" bind:value={startLocal} /></label>
                    <label>
                        Length in minutes<input
                            type="number"
                            min="15"
                            step="15"
                            bind:value={durationMin}
                        />
                    </label>
                    <label>
                        Where<input
                            type="text"
                            bind:value={location}
                            placeholder="Room 4, or the drill call"
                        />
                    </label>
                    <label>
                        Medal to aim for
                        <select bind:value={aim}>
                            <option value="gold">🥇 gold</option>
                            <option value="silver">🥈 silver</option>
                            <option value="bronze">🥉 bronze</option>
                            <option value="">no aim</option>
                        </select>
                    </label>
                </div>
                <label>
                    Teams that play, comma separated<input
                        type="text"
                        bind:value={teams}
                        placeholder={board?.teams.map((t) => t.team).join(', ') ||
                            'runtime-team, data-team'}
                    />
                </label>
                <div class="pairs" data-testid="plan-roles">
                    <span class="pairs-head">Roles</span>
                    {#each roles as r, i (i)}
                        <div class="pair">
                            <input type="text" aria-label="Role {i + 1}" bind:value={r.role} />
                            <input
                                type="text"
                                aria-label="Who is {r.role || `role ${i + 1}`}"
                                bind:value={r.who}
                                placeholder="who"
                            />
                            <button
                                type="button"
                                aria-label="Remove the role {r.role}"
                                onclick={() => (roles = roles.filter((_, j) => j !== i))}
                            >
                                ✕
                            </button>
                        </div>
                    {/each}
                    <button
                        type="button"
                        onclick={() => (roles = [...roles, { role: '', who: '' }])}
                    >
                        Add role
                    </button>
                </div>
                <div class="pairs" data-testid="plan-agenda">
                    <span class="pairs-head">Agenda, minutes from the start</span>
                    {#each agenda as a, i (i)}
                        <div class="pair agenda">
                            <input
                                type="number"
                                min="0"
                                aria-label="Minutes from the start of item {i + 1}"
                                bind:value={a.atMin}
                            />
                            <input
                                type="text"
                                aria-label="Agenda item {i + 1}"
                                bind:value={a.title}
                            />
                            <button
                                type="button"
                                aria-label="Remove the agenda item {a.title}"
                                onclick={() => (agenda = agenda.filter((_, j) => j !== i))}
                            >
                                ✕
                            </button>
                        </div>
                    {/each}
                    <button
                        type="button"
                        onclick={() =>
                            (agenda = [
                                ...agenda,
                                { atMin: (agenda.at(-1)?.atMin ?? 0) + 15, title: '' },
                            ])}
                    >
                        Add item
                    </button>
                </div>
                <p class="hint">
                    The plan is saved with the GameDay and shown on its page. A role with no one in
                    it is left out. It changes nothing of the runs or the score.
                </p>
            </fieldset>

            <details class="preview">
                <summary>The GameDay as TOON</summary>
                <pre class="mono" data-testid="plan-toon">{toon}</pre>
            </details>
        {:else}
            <label>
                Campaign TOON
                <textarea
                    rows="8"
                    bind:value={rawToon}
                    placeholder="title: Q3 drill&#10;experiments[1]:&#10;  - path: cpu-stress.toon&#10;    compliance_maps[0]:"
                ></textarea>
            </label>
            <label>
                Experiment TOONs (JSON map of path → TOON)
                <textarea
                    rows="6"
                    bind:value={rawExperiments}
                    placeholder={'{"cpu-stress.toon": "title: cpu stress\\nmethod[1]:\\n  - name: stress\\n    activity_type: action\\n    provider:\\n      type: native\\n      plugin: stress\\n      function: cpu"}'}
                ></textarea>
            </label>
        {/if}

        {#if !advanced && problems.length > 0}
            <ul class="problems">
                {#each problems as p (p)}<li>{p}</li>{/each}
            </ul>
        {/if}
        <div class="actions">
            <button
                class="primary"
                type="submit"
                disabled={registering || (advanced ? !rawToon.trim() : problems.length > 0)}
            >
                {registering ? 'Registering…' : 'Register the GameDay'}
            </button>
            <button type="button" onclick={() => (advanced = !advanced)}>
                {advanced ? 'Back to the guided plan' : 'Paste TOON instead'}
            </button>
        </div>
        {#if registerError}<State kind="error" style="margin-top: var(--space-3)">
                {registerError}
            </State>{/if}
    </form>
</Panel>

<Panel title="Run sheet for the day" style="margin-bottom: var(--space-4)">
    <div class="sheet" data-testid="run-sheet">
        <section>
            <h3>Before the day</h3>
            <ul>
                <li>
                    Book a time window and tell the on-call teams and anyone who watches the
                    targets.
                </li>
                <li>
                    Name the roles: a facilitator who runs the campaign and holds the stop button,
                    the teams who respond, observers, and a scribe.
                </li>
                <li>
                    On the page of the GameDay, look at its steps: it says which ones wait for an
                    approval, and an admin can allow them there before the day.
                </li>
                <li>
                    Check that the org file names the team of each experiment, for the leaderboard.
                </li>
                <li>Agree the goal and the medal to aim for. Gold is 0.90.</li>
            </ul>
        </section>
        <section>
            <h3>On the day</h3>
            <ul>
                <li>
                    <strong>Briefing, 15 min:</strong> the goal, the steps, the roles, how to stop.
                </li>
                <li>
                    <strong>Play, 45 to 90 min:</strong> start the campaign on the GameDay page. Teams
                    watch their dashboards and respond as they would to a real incident. The facilitator
                    stops a step that goes too far.
                </li>
                <li>
                    <strong>Score, 10 min:</strong> open the scoreboard together: the medal, the change
                    since last time, the achievements earned.
                </li>
            </ul>
        </section>
        <section>
            <h3>After the day</h3>
            <ul>
                <li>
                    <strong>Debrief, 30 min:</strong> what failed, what was slow, what surprised. A failed
                    step is a weakness found, which is what the day is for.
                </li>
                <li>Turn each weakness into a fix with an owner and a date.</li>
                <li>Book the rematch to earn the Comeback and climb the leaderboard.</li>
            </ul>
        </section>
    </div>
</Panel>

<style>
    .intro {
        color: var(--text-dim);
        margin: 0 0 var(--space-4);
    }
    form {
        display: flex;
        flex-direction: column;
        gap: var(--space-4);
    }
    fieldset {
        border: var(--border-width-sm) solid var(--border);
        border-radius: var(--radius-xl);
        padding: var(--space-3) var(--space-4);
        margin: 0;
        display: flex;
        flex-direction: column;
        gap: var(--space-3);
    }
    legend {
        font-weight: var(--font-weight-strong);
        padding: 0 var(--space-2);
    }
    .num {
        display: inline-block;
        min-width: var(--space-5);
        text-align: center;
        border-radius: var(--radius-pill);
        background: var(--accent);
        color: var(--on-accent);
        margin-right: var(--space-1);
    }
    label {
        display: flex;
        flex-direction: column;
        gap: var(--space-1);
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
    label.check {
        flex-direction: row;
        align-items: center;
        gap: var(--space-2);
    }
    textarea {
        background: var(--bg-raised);
        border: var(--border-width-sm) solid var(--border-input);
        color: var(--text);
        border-radius: var(--radius-xl);
        padding: var(--space-2) var(--space-3);
        font-family: var(--mono, monospace);
        font-size: var(--font-size-xs);
        resize: vertical;
    }
    .pick {
        display: flex;
        align-items: flex-end;
        gap: var(--space-3);
    }
    .pick label {
        flex: 1;
    }
    .steps {
        margin: 0;
        padding-left: var(--space-5);
        display: flex;
        flex-direction: column;
        gap: var(--space-2);
    }
    .steps li {
        display: grid;
        grid-template-columns: minmax(140px, 1fr) minmax(160px, 1fr) auto;
        align-items: end;
        gap: var(--space-3);
    }
    .step-name {
        padding-bottom: var(--space-2);
    }
    .moves {
        display: flex;
        gap: var(--space-1);
    }
    .targets {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
        gap: var(--space-3) var(--space-5);
        align-items: end;
    }
    .pairs {
        display: flex;
        flex-direction: column;
        gap: var(--space-2);
        align-items: flex-start;
    }
    .pairs-head {
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
    .pair {
        display: grid;
        grid-template-columns: minmax(120px, 1fr) minmax(160px, 2fr) auto;
        gap: var(--space-2);
        width: 100%;
    }
    .pair.agenda {
        grid-template-columns: minmax(70px, 100px) minmax(200px, 1fr) auto;
    }
    .medals {
        list-style: none;
        margin: 0;
        padding: 0;
        display: flex;
        flex-wrap: wrap;
        gap: var(--space-5);
    }
    .medal {
        font-size: var(--font-size-2xl);
    }
    .achievements {
        margin: 0;
        padding-left: var(--space-5);
        columns: 2 260px;
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
    .preview pre {
        background: var(--bg-raised);
        border-radius: var(--radius-xl);
        padding: var(--space-3);
        font-size: var(--font-size-xs);
        overflow: auto;
    }
    .problems {
        margin: 0;
        color: var(--warn);
        font-size: var(--font-size-xs);
    }
    .actions {
        display: flex;
        align-items: center;
        gap: var(--space-4);
    }
    .sheet {
        display: grid;
        grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
        gap: var(--space-5);
    }
    .sheet h3 {
        margin: 0 0 var(--space-2);
        font-size: var(--font-size-md);
    }
    .sheet ul {
        margin: 0;
        padding-left: var(--space-5);
        display: flex;
        flex-direction: column;
        gap: var(--space-2);
        font-size: var(--font-size-xs);
        color: var(--text-dim);
    }
</style>
