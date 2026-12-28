// The incidents that a connector reads from an incident tool, such as
// PagerDuty: how each reads on the page Incidents. The titles and the
// post-mortems come from the tool, and stay text.

import { fmtDuration } from './api';
import { when } from './incidents';
import type { ToolIncident, ToolIncidentStatus } from './types';

/** What a Viewer is told about the text it does not see. */
export const TOOL_OUTLINE_NOTE =
    'Your role reads the ids, services, times and links. An Operator also reads the title and the post-mortem.';

const STATUSES: Readonly<Record<ToolIncidentStatus, string>> = {
    open: 'open',
    over: 'over',
    withdrawn: 'taken back',
};

/** How the incident is in its tool. */
export const statusLabel = (status: ToolIncidentStatus): string => STATUSES[status];

/** The services the incident is linked to. */
export const servicesOf = (incident: ToolIncident): string[] =>
    incident.links.filter((link) => link.kind === 'service').map((link) => link.target);

/** How long the incident lasted, or why that is not known. */
export function lasted(incident: ToolIncident): string {
    if (incident.status === 'open') return 'still open';
    if (incident.ended_at === null) return 'the tool gives no end';
    const ms = Date.parse(incident.ended_at) - Date.parse(incident.started_at);
    return fmtDuration(ms * 1e6);
}

/** When the incident ended, in words. */
export function endText(incident: ToolIncident): string {
    if (incident.ended_at !== null) return when(incident.ended_at);
    return lasted(incident);
}

/** What stands where the post-mortem would be. */
export function noPostMortem(incident: ToolIncident): string {
    if (incident.status === 'open')
        return 'The incident is open. Tumult asks for it when it is over.';
    return `None yet. Tumult asks ${incident.tool} for it again each hour, for 30 days.`;
}
