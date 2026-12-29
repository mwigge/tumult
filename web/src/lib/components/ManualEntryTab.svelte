<script lang="ts">
    // Entry tab: the record of a DR exercise, or of any hand-executed test:
    // what was tested and the plan it fulfils, the recovery against its
    // targets, the people and the tester, the TLPT block of a TLPT, the
    // steps, the actions with owners and severities, and the attestation. The form state is owned by the page (bindable) so a
    // half-filled draft survives switching to another tab and back. Once the
    // draft is saved, evidence can be attached to it before it is submitted.
    import { api } from '#lib/api.js';
    import {
        checkForm,
        emptyForm,
        errorText,
        EXERCISE_TYPES,
        formToRecord,
        OUTCOMES,
        SEVERITIES,
        type ManualForm,
    } from '#lib/manual.js';
    import type { ManualDetail, ManualPlan } from '#lib/types.js';
    import ManualActionsEditor from './ManualActionsEditor.svelte';
    import ManualAttachments from './ManualAttachments.svelte';
    import ManualParticipantsEditor from './ManualParticipantsEditor.svelte';
    import ManualPlanPicker from './ManualPlanPicker.svelte';
    import ManualRecoveryFields from './ManualRecoveryFields.svelte';
    import ManualStepsEditor from './ManualStepsEditor.svelte';
    import ManualTesterFields from './ManualTesterFields.svelte';
    import ManualTlptFields from './ManualTlptFields.svelte';
    import Panel from './Panel.svelte';
    import State from './State.svelte';

    let {
        actor,
        allowedEnvironments = [],
        editingId = $bindable<string | null>(null),
        form = $bindable(),
        entryMsg = $bindable(),
        busy = $bindable(),
    }: {
        actor: string;
        allowedEnvironments?: string[];
        editingId?: string | null;
        form: ManualForm;
        entryMsg: { ok: boolean; text: string; problems?: string[] } | null;
        busy: boolean;
    } = $props();

    let plans: ManualPlan[] = $state([]);
    let draft: ManualDetail | null = $state(null);

    $effect(() => {
        api.manualPlans('planned')
            .then((r) => (plans = r.plans ?? []))
            .catch((e) => (entryMsg = { ok: false, text: errorText(e) }));
    });

    function loadDraft(id: string) {
        api.manualDetail(id)
            .then((d) => {
                if (editingId === id) draft = d;
            })
            .catch((e) => (entryMsg = { ok: false, text: errorText(e) }));
    }
    $effect(() => {
        const id = editingId;
        draft = null;
        if (id) loadDraft(id);
    });

    async function save(andSubmit: boolean) {
        entryMsg = null;
        const problems = checkForm(form, actor, allowedEnvironments);
        if (problems.length > 0) {
            entryMsg = { ok: false, text: 'The record is not saved yet.', problems };
            return;
        }
        const rec = formToRecord(form, actor);
        busy = true;
        try {
            if (editingId) {
                await api.manualUpdate(editingId, rec);
            } else {
                const created = await api.manualCreate(rec);
                editingId = created.id;
            }
            const id = editingId;
            if (andSubmit) await api.manualSubmit(id, rec.entered_by);
            entryMsg = {
                ok: true,
                text: andSubmit
                    ? `record ${id} created and submitted for verification`
                    : `draft ${id} saved`,
            };
            if (andSubmit) {
                form = emptyForm();
                editingId = null;
            }
        } catch (e) {
            entryMsg = { ok: false, text: errorText(e) };
        } finally {
            busy = false;
        }
    }
</script>

<div class="entry">
    <div class="grid cols-2">
        <Panel title="Exercise">
            <div class="form">
                <p class="note">Fields with a * are required.</p>
                <label>
                    <span class="must">Experiment name</span>
                    <input
                        type="text"
                        required
                        bind:value={form.experiment_name}
                        placeholder="payments-db failover to the standby"
                    />
                </label>
                <div class="row2">
                    <label>
                        Exercise type
                        <select bind:value={form.exercise_type}>
                            {#each EXERCISE_TYPES as t (t)}<option value={t}>{t}</option>{/each}
                        </select>
                    </label>
                    <label>
                        <span class="must">Executed at</span>
                        <input type="datetime-local" required bind:value={form.executed} />
                    </label>
                </div>
                <div class="row2">
                    <label>
                        Target system <input type="text" bind:value={form.target_system} />
                    </label>
                    <label>
                        <span class={{ must: allowedEnvironments.length > 0 }}>
                            Target environment
                        </span>
                        <input
                            type="text"
                            required={allowedEnvironments.length > 0}
                            bind:value={form.target_environment}
                        />
                    </label>
                </div>
                <ManualPlanPicker bind:form {plans} />
                <label>
                    <span class="must">Hypothesis</span>
                    <textarea
                        rows="2"
                        required
                        bind:value={form.hypothesis}
                        placeholder="What steady state did you expect?"></textarea>
                </label>
                <label>
                    <span class="must">Method</span>
                    <textarea
                        rows="3"
                        required
                        bind:value={form.method}
                        placeholder="How was the test executed?"></textarea>
                </label>
                <div class="row2">
                    <label>
                        <span class="must">Outcome</span>
                        <select required bind:value={form.outcome_status}>
                            <option value="">Choose the outcome</option>
                            {#each OUTCOMES as o (o)}<option value={o}>{o}</option>{/each}
                        </select>
                    </label>
                    <label>
                        Hypothesis held
                        <select bind:value={form.hypothesis_met}>
                            <option value="unknown">not recorded</option>
                            <option value="met">met</option>
                            <option value="not-met">not met</option>
                        </select>
                    </label>
                </div>
                <label>
                    Findings
                    <textarea rows="2" bind:value={form.findings}></textarea>
                </label>
                <label>
                    Findings severity
                    <select bind:value={form.findings_severity}>
                        <option value="">not set</option>
                        {#each SEVERITIES as s (s)}<option value={s}>{s}</option>{/each}
                    </select>
                </label>
                <div class="row2">
                    <label>Blast radius <input type="text" bind:value={form.blast_radius} /></label>
                    <label>
                        Duration (s) <input type="number" step="1" bind:value={form.duration_s} />
                    </label>
                </div>
                <label>
                    Framework refs (comma-sep) <input
                        type="text"
                        bind:value={form.framework_refs}
                        placeholder="dora.art24.6, ISO 27001 A.5.30"
                    />
                </label>
                <label>
                    Plan scenarios (comma-sep) <input
                        type="text"
                        bind:value={form.scenarios}
                        placeholder="premises_loss, power_outage"
                    />
                </label>
            </div>
        </Panel>
        <div class="stack">
            <Panel title="Recovery">
                <ManualRecoveryFields bind:form />
            </Panel>
            <Panel title="Participants">
                <ManualParticipantsEditor bind:rows={form.participants} />
            </Panel>
            <Panel title="Tester">
                <ManualTesterFields bind:form />
            </Panel>
            {#if form.exercise_type === 'tlpt'}
                <Panel title="TLPT">
                    <ManualTlptFields bind:form />
                </Panel>
            {/if}
        </div>
    </div>
    <Panel title="Steps">
        <ManualStepsEditor bind:rows={form.steps} />
    </Panel>
    <Panel title={form.exercise_type === 'tlpt' ? 'Remediation plan' : 'Actions'}>
        <ManualActionsEditor bind:rows={form.actions} />
    </Panel>
    <div class="grid cols-2">
        <Panel title="Attestation">
            <div class="form">
                <label>
                    Renewal due (optional)
                    <input type="date" bind:value={form.renewal} />
                </label>
                <label>
                    <span class="must">Attestation text</span>
                    <textarea
                        rows="5"
                        required
                        bind:value={form.attestation}
                        placeholder="I attest this record reflects the exercise as executed, and the findings are complete to the best of my knowledge."
                    ></textarea>
                </label>
                <p class="note">
                    Submitting locks the record. Each sign-off needs a reviewer other than
                    <b>{actor.trim() || 'the person entering it'}</b>. Verified records score like
                    automated runs (passed 100 / partial 75 / failed 50; inconclusive is excluded);
                    drafts and submitted records count toward coverage as pending.
                </p>
                <div class="actions">
                    <button class="btn" disabled={busy} onclick={() => save(false)}>
                        Save draft
                    </button>
                    <button class="btn primary" disabled={busy} onclick={() => save(true)}>
                        Save &amp; submit
                    </button>
                </div>
                {#if entryMsg?.problems}
                    <State kind="error">
                        {entryMsg.text}
                        <ul class="problems">
                            {#each entryMsg.problems as problem (problem)}
                                <li>{problem}</li>
                            {/each}
                        </ul>
                    </State>
                {:else if entryMsg}
                    <State kind={entryMsg.ok ? 'empty' : 'error'} role="status">
                        {entryMsg.text}
                    </State>
                {/if}
            </div>
        </Panel>
        <Panel title="Evidence">
            {#if draft?.experiment}
                <ManualAttachments
                    experimentId={draft.experiment.id}
                    attachments={draft.attachments}
                    status={draft.experiment.status}
                    {actor}
                    canWrite={true}
                    onchange={() => editingId && loadDraft(editingId)}
                />
            {:else}
                <p class="note">Save the draft to attach files and links to it.</p>
            {/if}
        </Panel>
    </div>
</div>

<style>
    .entry,
    .stack {
        display: flex;
        flex-direction: column;
        gap: var(--space-4);
    }
    /* The mark is for the eye; a screen reader has `required` of the field. */
    .must::after {
        content: ' *' / '';
        color: var(--warn);
    }
    .problems {
        margin: var(--space-2) auto 0;
        padding-left: var(--space-5);
        width: fit-content;
        text-align: left;
    }
</style>
