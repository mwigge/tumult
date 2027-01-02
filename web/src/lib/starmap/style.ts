// Star Map styling: pure functions from an API node or edge to the ECharts
// item that draws it. Every node is a circle filled with the colour of its
// kind. A lens changes the ring, the mark before the caption and the
// tooltip, never the node set, the fill or the position. Status is always
// double-encoded (ring colour plus ring width, dash or mark) so it
// survives greyscale.

import { STARMAP } from '../chart-theme.js';
import type { chartTokens } from '../echarts.js';
import type {
    ServiceLayers,
    StarDeclaredBy,
    StarDetail,
    StarDetailKey,
    StarDetailSource,
    StarEdge,
    StarKind,
    StarLiveness,
    StarNode,
    StarRel,
    StarSeenBy,
} from '../types.js';
import type { Point } from './layout.js';
import { layerLetters, layerWords } from '../layer.js';
import { percent } from '../slos.js';
import { fmtAgo, fmtDuration } from '../api.js';
import { strong, tip } from '../tooltip';
import type { Tip, TipLine } from '../tooltip';

export type Lens = 'evidence' | 'risk' | 'conformance' | 'layers';
export const LENSES: Lens[] = ['evidence', 'risk', 'conformance', 'layers'];

export type Tokens = ReturnType<typeof chartTokens>;

export interface StyleContext {
    lens: Lens;
    tokens: Tokens;
    /** Id of the selected node, if any. */
    selected: string | null;
    /** Current zoom factor of the graph, for level-of-detail labels. */
    zoom: number;
    nowNs: number;
    /** How each service was seen, by node id. */
    layers?: Record<string, ServiceLayers>;
}

/** Categories of the graph series, in ring order. */
export const KINDS: StarKind[] = [
    'org',
    'entity',
    'system',
    'component',
    'service',
    'workload',
    'host',
    'ext',
    'def',
    'run',
    'slo',
    'article',
    'gap',
    'cluster',
];

/** Diameter per kind, in pixels: room to be found and pointed at. */
const SIZE: Record<StarKind, number> = {
    org: 44,
    entity: 40,
    system: 40,
    component: 30,
    service: 34,
    workload: 30,
    host: 30,
    ext: 34,
    def: 30,
    run: 24,
    slo: 26,
    article: 26,
    gap: 28,
    cluster: 48,
};

/**
 * Fill per kind: one colour each, the same under every lens. None is a
 * status colour of either theme, and none is the yellow lost on white.
 */
export const KIND_COLOR: Record<StarKind, string> = STARMAP.kind;

/** What the legend calls a kind. */
export const KIND_NAME: Record<StarKind, string> = {
    org: 'org unit',
    entity: 'ICT entity',
    system: 'system',
    component: 'component',
    service: 'service',
    workload: 'workload',
    host: 'host',
    ext: 'external',
    def: 'experiment',
    run: 'run',
    slo: 'SLO',
    article: 'article',
    gap: 'gap',
    cluster: 'cluster',
};

/** What an entity type is called, when that says more than the kind it is drawn as. */
const THING_WORD = new Map([
    ['k8s.pod', 'pod'],
    ['container', 'container'],
    ['k8s.node', 'node'],
]);

/** `pod`, `container` or `node`, when entity events say the node is one. */
export function thingWord(n: StarNode): string | undefined {
    const type = n.details?.find((d) => d.key === 'entity_type')?.values[0];
    return type === undefined ? undefined : THING_WORD.get(type);
}

/** What a node is, in the word the drawer, the list and the tooltip show. */
export function kindWord(n: StarNode): string {
    return thingWord(n) ?? n.org_kind ?? n.kind;
}

/** Kinds that keep their caption when the map is zoomed out. */
const ALWAYS_LABELLED = new Set<StarKind>(['org', 'entity', 'system', 'cluster']);

/** Every relation the API names, in the order the legend lists them. */
export const RELS: StarRel[] = [
    'owns',
    'implements',
    'calls',
    'runs_on',
    'depends_on',
    'tested_by',
    'broke',
    'covers',
    'measures',
];

/** A relation of the API, or the link from a node to its parent. */
export type RelKey = StarRel | 'part_of';

/** Every relation the map draws, in the order the legend lists them. */
export const REL_KEYS: RelKey[] = [...RELS, 'part_of'];

/** How the line of a relation is drawn. */
export interface Stroke {
    color: string;
    width: number;
    /** `solid`, or the lengths of dash and gap in turn. */
    type: 'solid' | number[];
    opacity: number;
}

/**
 * Colour and dash per relation: two channels, so a relation is told from
 * the others also in greyscale. Every colour is a mid tone that stands
 * out on the dark and on the light panel, and none is a status colour.
 */
const REL_LINE: Record<Exclude<RelKey, 'broke' | 'part_of'>, [string, Stroke['type']]> = {
    owns: [STARMAP.relation.owns, [12, 4]],
    implements: [STARMAP.relation.implements, [10, 3, 2, 3]],
    calls: [STARMAP.relation.calls, 'solid'],
    runs_on: [STARMAP.relation.runs_on, [2, 3]],
    depends_on: [STARMAP.relation.depends_on, [12, 3, 5, 3]],
    tested_by: [STARMAP.relation.tested_by, [5, 4]],
    covers: [STARMAP.relation.covers, [10, 3, 2, 3, 2, 3]],
    measures: [STARMAP.relation.measures, [2, 7]],
};

const LINE_WIDTH = 1.6;
const BROKE_WIDTH = 3;

const SOON_NS = 14 * 86_400_000_000_000;
const DIMMED = 0.35;
/** Longest caption under a node, in characters. */
export const CAPTION = 16;

export interface ItemStyle {
    color: string;
    borderColor?: string;
    borderWidth?: number;
    borderType?: string | number[];
    opacity?: number;
    shadowBlur?: number;
    shadowColor?: string;
}

export interface StarItem {
    id: string;
    name: string;
    x: number;
    y: number;
    category: StarKind;
    symbol: string;
    symbolSize: number;
    itemStyle: ItemStyle;
    label: { show: boolean };
    raw: StarNode;
}

export interface StarLink {
    id: string;
    source: string;
    target: string;
    symbol: [string, string];
    /** Which relation the link draws. */
    rel: RelKey;
    lineStyle: Stroke & { curveness?: number };
    /** The caption along the edge; the relation as the API names it. */
    label: { show: boolean; formatter?: string; position?: string; distance?: number[] };
    /** On hover the caption is written also where it is left out at rest. */
    emphasis?: { label: { show: boolean } };
    /** The API edge, or null for a spine parent that has no edge. */
    raw: StarEdge | null;
}

/**
 * The label drawn next to a node. ECharts reads `{name|text}` in a label
 * as rich text; a zero-width space after every opening brace keeps a
 * name with braces in it literal without changing what is seen.
 */
export function labelText(n: StarNode): string {
    return n.label.replace(/\{/g, '{\u200b');
}

export function labelShown(kind: StarKind, zoom: number): boolean {
    return zoom >= 1 || ALWAYS_LABELLED.has(kind);
}

export type Status = 'ok' | 'warn' | 'fail';

const severe = (worst: string | null) => worst === 'critical' || worst === 'high';

/**
 * Critical or important functions that must reach a node before the risk
 * lens marks it: one function needing a peer is a plain dependency, two
 * sharing it is a concentration.
 */
export const CONCENTRATION = 2;

const concentrated = (n: StarNode) => (n.dora?.critical_functions ?? 0) >= CONCENTRATION;

function riskStatus(n: StarNode): Status | null {
    if (n.risks.open > 0) return severe(n.risks.worst) ? 'fail' : 'warn';
    return concentrated(n) ? 'warn' : null;
}

function conformanceStatus(n: StarNode): Status | null {
    if (n.conformance === 'spine') return 'ok';
    if (n.conformance === 'target') return 'warn';
    if (n.conformance === 'none') return 'fail';
    return null;
}

function evidenceStatus(n: StarNode): Status | null {
    if (n.evidence.failed > 0) return 'fail';
    if (n.evidence.runs + n.evidence.manual > 0) return 'ok';
    return null;
}

/** What the lens says about a node, or null when it says nothing. `seen` is
    how the node was seen, for the lens of the layers: only a gap is marked. */
export function statusOf(n: StarNode, lens: Lens, seen?: ServiceLayers): Status | null {
    if (lens === 'layers') return seen?.places.some((p) => p.state === 'gap') ? 'fail' : null;
    if (lens === 'risk') return riskStatus(n);
    if (lens === 'conformance') return conformanceStatus(n);
    return evidenceStatus(n);
}

/** The mark before a caption and the ring width: status never by colour alone. */
export const STATUS_MARK: Record<Status, string> = { ok: '\u2713', warn: '!', fail: '\u2715' };
const RING: Record<Status, number> = { ok: 2.5, warn: 3.5, fail: 4.5 };

/**
 * The caption under a node: the mark of the lens, then its name, cut to
 * `limit` characters. The full name is in the tooltip. The lens of the
 * layers has its letters on the line below, see `noteOf`.
 */
export function caption(n: StarNode, lens: Lens, limit = CAPTION): string {
    const status = lens === 'layers' ? null : statusOf(n, lens);
    const mark = status ? STATUS_MARK[status] : '';
    const name = n.label.length > limit ? `${n.label.slice(0, limit - 1)}\u2026` : n.label;
    const text = labelText({ ...n, label: name });
    return mark ? `${mark} ${text}` : text;
}

/**
 * The small line under a name: the letters of the places a service was seen
 * from, and its kind when a neighbour has the same name (`twin`).
 */
export function noteOf(n: StarNode, c: StyleContext, twin: boolean): string {
    const seen = c.lens === 'layers' ? c.layers?.[n.id] : undefined;
    const kind = twin ? (thingWord(n) ?? KIND_NAME[n.kind]) : '';
    return [seen ? layerLetters(seen.places) : '', kind].filter(Boolean).join(' · ');
}

function ring(n: StarNode, c: StyleContext): Partial<ItemStyle> {
    const status = statusOf(n, c.lens, c.layers?.[n.id]);
    if (!status) return { borderColor: c.tokens.axis, borderWidth: 1 };
    return { borderColor: c.tokens[status], borderWidth: RING[status] };
}

function gapStyle(n: StarNode, t: Tokens): Partial<ItemStyle> {
    if (n.gap === 'missing' || n.kind === 'gap') {
        return {
            color: t.tooltip.backgroundColor,
            borderColor: t.text,
            borderWidth: 2,
            borderType: 'dashed',
        };
    }
    if (n.gap === 'stale') return { borderColor: t.warn, borderWidth: 2.5, borderType: [2, 3] };
    return {};
}

/** Every risk on the node is suppressed: dimmed, never absent. */
function suppressedStyle(n: StarNode, c: StyleContext): Partial<ItemStyle> {
    if (n.risks.open > 0 || n.risks.suppressed <= 0) return {};
    const expires = n.risks.suppression_expires_ns;
    if (expires !== null && expires - c.nowNs <= SOON_NS) {
        return {
            opacity: DIMMED,
            borderColor: c.tokens.warn,
            borderWidth: 1.5,
            borderType: 'dotted',
        };
    }
    return { opacity: DIMMED, borderColor: c.tokens.text, borderWidth: 1.5, borderType: 'dotted' };
}

/**
 * A workload or a host that entity events stopped reporting, or reported deleted:
 * dimmed, with a dashed ring of its own for each.
 */
function livenessStyle(n: StarNode, t: Tokens): Partial<ItemStyle> {
    if (n.liveness === 'expired') {
        return { opacity: DIMMED, borderColor: t.warn, borderWidth: 2, borderType: [6, 3] };
    }
    if (n.liveness === 'gone') {
        return { opacity: DIMMED, borderColor: t.text, borderWidth: 2, borderType: [8, 4] };
    }
    return {};
}

function selectedStyle(n: StarNode, c: StyleContext): Partial<ItemStyle> {
    if (n.id !== c.selected) return {};
    const accent = c.tokens.accent;
    return { borderColor: accent, borderWidth: 5, shadowBlur: 16, shadowColor: accent };
}

function size(n: StarNode): number {
    const base = SIZE[n.kind];
    if (n.kind === 'cluster') return base + Math.min(16, Math.log2(1 + (n.members ?? 0)) * 3);
    return base + Math.min(6, Math.max(0, n.criticality_weight - 1) * 3);
}

/** The graph data item for one node at its layout position. */
export function toItem(n: StarNode, at: Point, c: StyleContext): StarItem {
    return {
        id: n.id,
        name: n.id,
        x: at[0],
        y: at[1],
        category: n.kind,
        symbol: 'circle',
        symbolSize: size(n),
        itemStyle: {
            color: KIND_COLOR[n.kind],
            ...ring(n, c),
            ...gapStyle(n, c.tokens),
            ...suppressedStyle(n, c),
            ...livenessStyle(n, c.tokens),
            ...selectedStyle(n, c),
        },
        label: { show: n.id === c.selected || labelShown(n.kind, c.zoom) },
        raw: n,
    };
}

/**
 * The line of a relation: what a run broke is red and thick, the link to
 * a parent thin and grey, every other relation has its colour and dash.
 */
export function relStroke(rel: RelKey, t: Tokens): Stroke {
    if (rel === 'part_of') return { color: t.text, width: 1, type: 'solid', opacity: 0.55 };
    if (rel === 'broke') return { color: t.fail, width: BROKE_WIDTH, type: 'solid', opacity: 0.85 };
    const [color, type] = REL_LINE[rel];
    return { color, width: LINE_WIDTH, type, opacity: 0.85 };
}

function lineStyle(e: StarEdge, c: StyleContext): Stroke {
    const stroke = relStroke(e.rel, c.tokens);
    if (e.rel !== 'calls') return stroke;
    // Traffic widens a call, but it stays thinner than what a run broke.
    return { ...stroke, width: stroke.width + Math.min(1, Math.log10(1 + (e.weight ?? 0)) / 3) };
}

/** The relation as it is written along an edge: `RUNS_ON`. */
export function relCaption(rel: StarRel): string {
    return rel.toUpperCase();
}

/** The graph link for one edge: an arrow that carries its relation. */
export function toLink(e: StarEdge, c: StyleContext): StarLink {
    return {
        id: e.id,
        source: e.from,
        target: e.to,
        symbol: ['none', 'arrow'],
        rel: e.rel,
        lineStyle: lineStyle(e, c),
        label: { show: true, formatter: relCaption(e.rel) },
        raw: e,
    };
}

/** The relation written on the link from a node to its parent. */
export const PART_OF = 'PART_OF';

/** The name of a relation on the map and in the legend. */
export function relName(rel: RelKey): string {
    return rel === 'part_of' ? PART_OF : relCaption(rel);
}

/**
 * The link from a child to a parent the API joins by no edge (an org unit
 * under its parent unit, a component in its system). It draws the `parent`
 * of the node: a thin grey arrow, so that it reads as structure.
 */
export function toSpineLink(child: string, parent: string, c: StyleContext): StarLink {
    return {
        id: `spine|${child}`,
        source: child,
        target: parent,
        symbol: ['none', 'arrow'],
        rel: 'part_of',
        lineStyle: relStroke('part_of', c.tokens),
        label: { show: true, formatter: PART_OF },
        raw: null,
    };
}

const day = (ns: number) => new Date(ns / 1_000_000).toISOString().slice(0, 10);

function suppressionLine(n: StarNode): string | null {
    if (n.risks.suppressed <= 0) return null;
    const who = n.risks.suppressed_by ?? 'unknown';
    const until =
        n.risks.suppression_expires_ns === null
            ? 'with no expiry'
            : `until ${day(n.risks.suppression_expires_ns)}`;
    return `suppressed by ${who} ${until}: ${n.risks.suppression_reason ?? ''}`;
}

function riskLine(n: StarNode): string | null {
    if (n.risks.open + n.risks.suppressed <= 0) return null;
    const worst = n.risks.worst ? ` (worst ${n.risks.worst})` : '';
    return `risks: ${n.risks.open} open${worst}, ${n.risks.suppressed} suppressed`;
}

function gapLines(n: StarNode): string[] {
    if (!n.gap) return [];
    const wanted = n.gap === 'missing' ? 'missing' : 'stale';
    const names = Object.entries(n.evidence.by_discipline)
        .filter(([, status]) => status === wanted)
        .map(([discipline]) => discipline);
    const head = n.gap === 'missing' ? 'no evidence' : 'stale evidence';
    const lines = [names.length ? `${head}: ${names.join(', ')}` : head];
    if (n.risks.recommended.length) {
        lines.push(`recommended: ${n.risks.recommended.join(', ')}`);
    }
    return lines;
}

function evidenceLine(n: StarNode): string | null {
    const e = n.evidence;
    if (e.runs + e.manual <= 0) return null;
    const last = e.last_run_ns === null ? '' : `, last ${day(e.last_run_ns)}`;
    return `${e.runs} runs (${e.failed} failed), ${e.manual} manual${last}`;
}

function headLine(n: StarNode): TipLine {
    const env = n.env ? ` · ${n.env}` : '';
    return [strong(n.label), ` (${kindWord(n)}${env})`];
}

const FLAG_TEXT: Record<string, string> = {
    malformed_id: 'the entity id does not follow the agreed form',
    multiple_owners: 'telemetry reports more than one owner',
    owner_conflict: 'telemetry, org.yaml and the function register name different owners',
    sources_differ: 'two sources name another owner or tier; the first one listed counts',
};

/** What a flag on a node means, in words; an unknown flag is shown as is. */
export function flagText(flag: string): string {
    return FLAG_TEXT[flag] ?? flag;
}

/** Who declared a node or an edge, when, and what the source says of it. */
export function declaredByLine(by: StarDeclaredBy): string {
    const at =
        by.imported_at_ns === null
            ? 'before 3.1.4'
            : `${new Date(by.imported_at_ns / 1_000_000).toISOString().slice(0, 16).replace('T', ' ')} UTC`;
    const said = [by.owner && `owner ${by.owner}`, by.tier && `tier ${by.tier}`].filter(Boolean);
    return `${by.source}, imported ${at}${said.length > 0 ? `: ${said.join(', ')}` : ''}`;
}

/** What a connected tool measured of a service or a call; empty when it says nothing. */
function measured(by: StarSeenBy): string {
    const said = [
        by.calls_per_s === null ? null : `${Number(by.calls_per_s.toPrecision(3))} calls/s`,
        by.error_share === null ? null : `${percent(by.error_share)} errors`,
        by.p99_ns === null ? null : `p99 ${fmtDuration(by.p99_ns)}`,
    ].filter((part) => part !== null);
    return said.length > 0 ? `: ${said.join(', ')}` : '';
}

/** Which connected tool saw a service or a call, when, and what it measured. */
export function seenByLine(by: StarSeenBy): string {
    const at = `last seen ${fmtAgo(by.last_seen_ns)}, first ${fmtAgo(by.first_seen_ns)}`;
    return `${by.source}, ${at}${measured(by)}`;
}

const LIVENESS_TEXT: Record<StarLiveness, string> = {
    live: 'live: entity events report it',
    expired: 'expired: no entity event in three report intervals',
    gone: 'gone: entity events reported it deleted',
};

/** How the SLO of an `slo` node stands over its window; null on any other node. */
export function sloLine(n: StarNode): string | null {
    if (!n.slo) return null;
    const objective = `objective ${percent(n.slo.target)} over ${n.slo.window_days} days`;
    const reading =
        n.slo.attainment === null
            ? 'no event to judge yet'
            : `attainment ${percent(n.slo.attainment)}`;
    return `SLO ${n.slo.status}: ${reading}, ${objective}`;
}

/** How recently entity events reported a node, in words. */
export function livenessText(liveness: StarLiveness): string {
    return LIVENESS_TEXT[liveness];
}

const DETAIL_LABEL: Record<StarDetailKey, string> = {
    host_id: 'host id',
    host_name: 'host name',
    ip: 'IP address',
    mac: 'MAC address',
    arch: 'architecture',
    host_type: 'machine type',
    os: 'operating system',
    os_version: 'OS version',
    cloud: 'cloud',
    region: 'region',
    zone: 'zone',
    version: 'version',
    endpoint: 'address',
    network_peer: 'network peer',
    transport: 'transport',
    protocol: 'protocol',
    database: 'database',
    db_instance: 'database instance',
    entity_type: 'entity type',
    namespace: 'namespace',
    node: 'node',
    phase: 'phase',
    image: 'image',
};

/**
 * The name of a detail in the drawer. A service has no host name and no
 * address of its own: it runs on hosts and was reached at addresses.
 */
export function detailLabel(key: StarDetailKey, kind: StarNode['kind']): string {
    if (kind === 'service' && key === 'host_name') return 'runs on';
    if (kind === 'service' && key === 'endpoint') return 'reached at';
    return DETAIL_LABEL[key] ?? key;
}

/** The values of a detail as one line, which says when there are more. */
export function detailText(detail: StarDetail): string {
    const listed = detail.values.join(', ');
    return detail.more ? `${listed}, and more` : listed;
}

/** Who can tell a detail, as the drawer heads its group, in the order it lists them. */
const DETAIL_SOURCES: [StarDetailSource, string][] = [
    ['entity_events', 'Told by entity events'],
    ['own_spans', 'From its own traces'],
    ['caller_spans', 'Seen by its callers'],
];

/** The details of a node under who told them; a source that told nothing has no group. */
export function detailGroups(details: StarDetail[]) {
    return DETAIL_SOURCES.map(([source, title]) => ({
        source,
        title,
        details: details.filter((d) => d.source === source),
    })).filter((group) => group.details.length > 0);
}

const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/**
 * What hangs below an entity or an org unit. An entity is a gap only when
 * every system below it is, so the first line says how many it hides.
 */
export function rollupLines(n: StarNode): string[] {
    const r = n.rollup;
    if (!r) return [];
    const stale = r.stale_systems > 0 ? `, ${r.stale_systems} stale` : '';
    return [
        `${r.untested_systems} of ${count(r.systems, 'system')} untested${stale}`,
        `below: ${count(r.gaps, 'gap')}, ${count(r.failed, 'failed run')}, ` +
            `${count(r.risks_open, 'open risk')}, ${r.risks_suppressed} suppressed`,
    ];
}

/** How many critical or important functions reach an external peer. */
function concentrationLine(n: StarNode): string | null {
    if (!n.dora) return null;
    return `reached by ${count(n.dora.critical_functions, 'critical or important function')}`;
}

function detailLines(n: StarNode): string[] {
    const lines: string[] = [];
    if (n.tier) lines.push(`tier: ${n.tier}`);
    const concentration = concentrationLine(n);
    if (concentration) lines.push(concentration);
    if (n.posture) lines.push(`resilience: ${n.posture.score.toFixed(1)} (${n.posture.band})`);
    if (n.conflict) lines.push('reports more than one entity id');
    for (const flag of n.flags) lines.push(flagText(flag));
    lines.push(...rollupLines(n));
    const slo = sloLine(n);
    if (slo) lines.push(slo);
    // An SLO is saved in Krönika, and its numbers come from telemetry.
    if (n.declared && n.kind !== 'slo') lines.push('declared only, not seen in telemetry');
    for (const by of n.declared_by) lines.push(`declared by ${declaredByLine(by)}`);
    for (const by of n.seen_by) lines.push(`seen by ${seenByLine(by)}`);
    if (n.liveness) lines.push(livenessText(n.liveness));
    if (n.members !== null) lines.push(`${n.members} nodes collapsed; click to expand`);
    return lines;
}

/**
 * Tooltip of a node under the active lens. The lines here are plain
 * text: `tip` escapes every one of them.
 */
export function tooltipHtml(n: StarNode, c: StyleContext): Tip {
    const lines: TipLine[] = [headLine(n), ...detailLines(n)];
    if (c.lens === 'conformance' && n.kind === 'service') {
        lines.push(`conformance: ${n.conformance ?? 'unknown'}`);
    }
    const seen = c.layers?.[n.id];
    if (c.lens === 'layers' && seen) lines.push(layerWords(seen.places));
    lines.push(evidenceLine(n), ...gapLines(n), riskLine(n), suppressionLine(n));
    return tip(...lines);
}

const REL_TEXT: Record<StarRel, string> = {
    owns: 'owns',
    implements: 'implements',
    calls: 'calls',
    runs_on: 'runs on',
    depends_on: 'depends on',
    tested_by: 'tested by',
    broke: 'broke',
    covers: 'covers',
    measures: 'measures',
};

/**
 * Which critical or important functions reach an external peer, for the
 * drawer: the ids the API lists, then how many it left out.
 */
export function concentrationNote(n: StarNode): string {
    if (!n.dora) return '';
    const { critical_functions: total, functions } = n.dora;
    const more = total > functions.length ? ` and ${total - functions.length} more` : '';
    return (
        `Reached through calls by ${functions.join(', ')}${more}. ` +
        'It supports a concentration review; it is not a count of providers.'
    );
}

/** Tooltip of an edge. */
export function edgeTooltipHtml(e: StarEdge): Tip {
    const head = `${e.from} ${REL_TEXT[e.rel]} ${e.to}`;
    const by = (e.declared_by ?? []).map((one) => `declared by ${declaredByLine(one)}`);
    const seen = (e.seen_by ?? []).map((one) => `seen by ${seenByLine(one)}`);
    if (e.weight === undefined) return tip(head, `source: ${e.source}`, ...by, ...seen);
    return tip(head, `${e.weight} calls, ${e.errors ?? 0} errors · source: ${e.source}`, ...seen);
}

/** Tooltip of a PART_OF link: which node is part of which, and where that comes from. */
export function spineTooltipHtml(child: string, parent: string): Tip {
    return tip(`${child} part of ${parent}`, 'source: the parent of the node');
}
