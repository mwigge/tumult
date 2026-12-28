// The incidents that a connector reads from an incident tool, such as
// PagerDuty: how each reads on the page Incidents. The titles and the
// post-mortems come from the tool, and stay text.

import { fmtAgo, fmtDuration } from './api';
import { when } from './incidents';
import type { ToolIncident, ToolIncidentStatus } from './types';

/** What a Viewer is told about the text it does not see. */
export const TOOL_OUTLINE_NOTE =
    'Your role reads the ids, services, times and links. An Operator also reads the title and the post-mortem.';

const STATUSES: Readonly<Record<ToolIncidentStatus, string>> = {
    open: 'open',
    over: 'over',
    withdrawn: 'taken back',
    unknown: 'unknown',
};

/** How the incident is in its tool. */
export const statusLabel = (status: ToolIncidentStatus): string => STATUSES[status];

/** The services the incident is linked to. */
export const servicesOf = (incident: ToolIncident): string[] =>
    incident.links.filter((link) => link.kind === 'service').map((link) => link.target);

/** How long the incident lasted, or why that is not known. */
export function lasted(incident: ToolIncident): string {
    if (incident.status === 'open') return 'still open';
    if (incident.status === 'unknown') {
        const at = incident.last_read_at;
        return at ? `open when last read, ${fmtAgo(Date.parse(at) * 1e6)}` : 'open when last read';
    }
    if (incident.ended_at === null) return 'the tool gives no end';
    const ms = Date.parse(incident.ended_at) - Date.parse(incident.started_at);
    return fmtDuration(ms * 1e6);
}

/** When the incident ended, in words. */
export function endText(incident: ToolIncident): string {
    if (incident.ended_at !== null) return when(incident.ended_at);
    return lasted(incident);
}

/** That nothing reads the incident any more. */
const notRead = (incident: ToolIncident): string =>
    `The connector ${incident.connector} does not read the incidents of ${incident.environment} any more`;

/** Why nobody can tell if an incident ended; `null` for any other incident. */
export function notReadText(incident: ToolIncident): string | null {
    if (incident.status !== 'unknown') return null;
    const at = incident.last_read_at ? `, ${when(incident.last_read_at)}` : '';
    return `It was open when Tumult last read it${at}. ${notRead(incident)}, so Tumult can not tell if it ended.`;
}

/** What stands where the post-mortem would be. */
export function noPostMortem(incident: ToolIncident): string {
    if (incident.status === 'withdrawn')
        return `${incident.tool} took the incident back or no longer shows it to Tumult, so Tumult keeps no text of it.`;
    if (!incident.is_read) return `None. ${notRead(incident)}.`;
    if (incident.status === 'open')
        return 'The incident is open. Tumult asks for it when it is over.';
    return `None yet. Tumult asks ${incident.tool} for it again each hour, for 30 days.`;
}
