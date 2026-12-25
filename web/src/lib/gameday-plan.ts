// A GameDay as the planning form holds it, and the TOON text the daemon
// registers. The form only writes fields of the GameDay format; the run
// sheet of the day is guidance and is not part of the definition.

// What a day starts with. The draft of a GameDay over MCP starts with the
// same: a test of tumult-mcp reads this file.
import DAY from './gameday-day.json';

/** One step of the plan: a registered experiment and the articles it covers. */
export interface PlanStep {
    registryId: string;
    name: string;
    /** Requirement ids, such as `Art. 25`, comma separated as typed. */
    complianceMaps: string;
}

/** A role on the day and who holds it. */
export interface PlanRole {
    role: string;
    who: string;
}

/** An item of the agenda, minutes from the start of the day. */
export interface PlanAgendaItem {
    atMin: number;
    title: string;
}

/** How the day is held. Empty fields are left out of the GameDay. */
export interface DayPlanForm {
    /** RFC 3339 with an offset, or empty. */
    startsAt: string;
    durationMin: number | null;
    location: string;
    /** `gold`, `silver`, `bronze`, or empty for no aim. */
    aim: string;
    /** Teams, comma separated as typed. */
    teams: string;
    roles: PlanRole[];
    agenda: PlanAgendaItem[];
}

/** The roles of a day, to fill in. */
export const DEFAULT_ROLES: readonly string[] = DAY.roles;

/** The agenda of a day of two hours. */
export const DEFAULT_AGENDA: readonly PlanAgendaItem[] = DAY.agenda;

/** The GameDay that the planning form builds. */
export interface GameDayPlan {
    title: string;
    description: string;
    /** Tags, comma separated as typed. */
    tags: string;
    steps: PlanStep[];
    /** The share of steps that must pass, 0 to 1. */
    passThreshold: number;
    /** Seconds to recover for a step that declares no RTO target. */
    mttrTargetS: number;
    /** Whether a step that measured no recovery counts as a failed one. */
    recoveryRequired: boolean;
    /** How the day is held. */
    day: DayPlanForm;
}

/** What a new plan starts with. */
export const PLAN_DEFAULTS = {
    passThreshold: DAY.passThreshold,
    mttrTargetS: DAY.mttrTargetS,
    recoveryRequired: DAY.recoveryRequired,
    durationMin: DAY.durationMin,
    aim: DAY.aim,
} as const;

/**
 * The steps that a link asks for in `experiments`: the registry ids of the
 * definitions that are there, in its order.
 */
export function stepsOfLink(
    query: Pick<URLSearchParams, 'get'>,
    definitions: readonly { id: string; name: string }[],
): PlanStep[] {
    return listOf(query.get('experiments') ?? '').flatMap((id) => {
        const found = definitions.find((definition) => definition.id === id);
        return found ? [{ registryId: found.id, name: found.name, complianceMaps: '' }] : [];
    });
}

/**
 * Whether the experiment `toon` has a steady state to watch. Without one its
 * run never measures a recovery. The daemon reads the file; this looks for
 * the block alone.
 */
export function hasSteadyState(toon: string): boolean {
    return /^steady_state_hypothesis:[ \t\r]*$/m.test(toon);
}

/** The items of a comma separated list, trimmed, with no empty ones. */
export function listOf(text: string): string[] {
    return text
        .split(',')
        .map((item) => item.trim())
        .filter((item) => item !== '');
}

/** A string as TOON keeps it: always quoted, so no word can read as a number or a key. */
function str(value: string): string {
    return JSON.stringify(value);
}

/** An inline TOON list: `key[2]: "a", "b"`. */
function inline(key: string, items: string[]): string {
    return `${key}[${items.length}]:${items.length ? ' ' + items.map(str).join(', ') : ''}`;
}

/** The file name of step `index` in the experiment map: unique, as one experiment can run twice. */
export function stepPath(index: number, name: string): string {
    const slug = name
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, '-')
        .replace(/^-+|-+$/g, '')
        .slice(0, 48);
    return `${index + 1}-${slug || 'step'}.toon`;
}

/** What is still missing for the plan to be registered, in words; empty when it is ready. */
export function planProblems(plan: GameDayPlan): string[] {
    const problems: string[] = [];
    if (!plan.title.trim()) problems.push('Give the GameDay a title.');
    if (plan.steps.length === 0) problems.push('Pick at least one experiment.');
    if (!(plan.passThreshold >= 0 && plan.passThreshold <= 1))
        problems.push('The pass threshold is a share from 0 to 1.');
    if (!(plan.mttrTargetS > 0))
        problems.push('The recovery target is a number of seconds above 0.');
    const day = plan.day;
    if (day.durationMin !== null && !(day.durationMin >= 1))
        problems.push('The day lasts at least one minute.');
    const agenda = day.agenda.filter((a) => a.title.trim());
    agenda.forEach((a, i) => {
        if (i > 0 && a.atMin < agenda[i - 1].atMin)
            problems.push(`The agenda item "${a.title.trim()}" comes before the one above it.`);
        if (day.durationMin && a.atMin >= day.durationMin)
            problems.push(`The agenda item "${a.title.trim()}" is after the end of the day.`);
    });
    return problems;
}

/** A number as TOON keeps a float: `30` is written `30.0`. */
function float(value: number): string {
    return Number.isInteger(value) ? value.toFixed(1) : String(value);
}

/**
 * The time of a `datetime-local` field (`2026-12-17T09:00`) as RFC 3339 with
 * the offset of that time in the browser's zone, or empty. `offsetMin` is
 * the offset east of UTC in minutes; by default that of the browser.
 */
export function rfc3339(local: string, offsetMin?: number): string {
    if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/.test(local)) return '';
    const offset = offsetMin ?? -new Date(local).getTimezoneOffset();
    const sign = offset < 0 ? '-' : '+';
    const abs = Math.abs(offset);
    const hh = String(Math.floor(abs / 60)).padStart(2, '0');
    const mm = String(abs % 60).padStart(2, '0');
    return `${local.slice(0, 16)}:00${sign}${hh}:${mm}`;
}

/** The plan section of the GameDay, or no lines when nothing of the day is set. */
function dayLines(day: DayPlanForm): string[] {
    const lines: string[] = [];
    if (day.startsAt) lines.push(`  starts_at: ${str(day.startsAt)}`);
    if (day.durationMin) lines.push(`  duration_min: ${Math.round(day.durationMin)}`);
    if (day.location.trim()) lines.push(`  location: ${str(day.location.trim())}`);
    if (day.aim) lines.push(`  aim: ${str(day.aim)}`);
    const teams = listOf(day.teams);
    if (teams.length) lines.push(`  ${inline('teams', teams)}`);
    const roles = day.roles.filter((r) => r.role.trim() && r.who.trim());
    if (roles.length) {
        lines.push(`  roles[${roles.length}]:`);
        for (const r of roles) {
            lines.push(`    - role: ${str(r.role.trim())}`, `      who: ${str(r.who.trim())}`);
        }
    }
    const agenda = day.agenda.filter((a) => a.title.trim());
    if (agenda.length) {
        lines.push(`  agenda[${agenda.length}]:`);
        for (const a of agenda) {
            lines.push(
                `    - at_min: ${Math.round(a.atMin)}`,
                `      title: ${str(a.title.trim())}`,
            );
        }
    }
    return lines.length ? ['', 'plan:', ...lines] : [];
}

/** The TOON text of the GameDay. */
export function planToon(plan: GameDayPlan): string {
    const lines = [`title: ${str(plan.title.trim())}`];
    if (plan.description.trim()) lines.push(`description: ${str(plan.description.trim())}`);
    const tags = listOf(plan.tags);
    if (tags.length) lines.push(inline('tags', tags));
    lines.push('', `experiments[${plan.steps.length}]:`);
    plan.steps.forEach((step, index) => {
        lines.push(`  - path: ${str(stepPath(index, step.name))}`);
        lines.push(`    ${inline('compliance_maps', listOf(step.complianceMaps))}`);
    });
    lines.push(
        '',
        'scoring:',
        `  pass_threshold: ${float(plan.passThreshold)}`,
        `  mttr_target_s: ${float(plan.mttrTargetS)}`,
        `  recovery_required: ${plan.recoveryRequired}`,
        ...dayLines(plan.day),
    );
    return lines.join('\n') + '\n';
}
