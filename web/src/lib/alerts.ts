// The Alerts page and the alerts of a run: how the receiver reads, how an
// alert reads, and the lines that connect Alertmanager. The texts of an
// alert come from another tool. The page shows them as text, and never
// makes a link of an address that is not on the web.

import { fmtAgo, fmtDuration, fmtTs } from './api';
import type {
    Alert,
    AlertReceiver,
    AlertState,
    AlertSuggestion,
    Connector,
    ConnectorFeed,
} from './types';

/** The guide that connects Alertmanager and Grafana. */
export const ALERTS_GUIDE_URL = 'https://tumult.rs/guides/receive-alerts.html';

/** What a Viewer is told about the text it does not see. */
export const ALERTS_OUTLINE_NOTE =
    'Your role reads the names, services and times. An Operator also reads the labels and the description.';

/** What the page lists: the open alerts, the others, or both. */
export const ALERT_STATES: readonly { value: AlertState | 'all'; label: string }[] = [
    { value: 'all', label: 'all' },
    { value: 'open', label: 'open' },
    { value: 'past', label: 'past' },
];

/** The kinds of tool that alerts come from. */
export const ALERT_SOURCES = [
    { value: 'all', label: 'all' },
    { value: 'alertmanager', label: 'Alertmanager' },
    { value: 'grafana', label: 'Grafana' },
    { value: 'signoz', label: 'SigNoz' },
    { value: 'dynatrace', label: 'Dynatrace' },
] as const;

/** The name of the tool `source`. */
export const sourceLabel = (source: Alert['source']): string =>
    ALERT_SOURCES.find((known) => known.value === source)?.label ?? source;

/** The guide that connects a tool, such as SigNoz. */
export const CONNECT_GUIDE_URL = 'https://tumult.rs/operate/connect-your-tools.html';

/** What a feed of a connector is called in a sentence. */
const feedName = (feed: ConnectorFeed): string =>
    feed.feed === 'runs' ? 'runs sent back' : feed.feed;

/** What a connector reads and sends, and when it last worked. */
export function connectorText(connector: Connector): string {
    const does = connector.feeds.map(feedName).join(', ');
    const good = connector.feeds.map((feed) => feed.last_good_ns ?? 0);
    const last = Math.max(0, ...good);
    const when = last === 0 ? 'nothing read yet' : `last good read ${fmtAgo(last)}`;
    return `${connector.kind}, ${connector.environment}: ${does}; ${when}.`;
}

/** One line for each feed of a connector that a person should look at. */
export function connectorLines(connector: Connector): string[] {
    return connector.feeds.flatMap((feed) => {
        const name = feedName(feed);
        if (feed.state === 'degraded') {
            const why = feed.problem ?? 'the last try failed. An Operator reads why';
            const last =
                feed.last_good_ns === null ? '' : ` It last worked ${fmtAgo(feed.last_good_ns)}.`;
            return [`${name}: ${why.replace(/\.$/, '')}.${last}`];
        }
        return feed.note === null ? [] : [`${name}: ${feed.note}.`];
    });
}

/** What the state of the receiver means, and what to do. */
export function receiverText(receiver: AlertReceiver): string {
    const last = receiver.last_notice_ns;
    const heard = last === null ? '' : ` The last alert came ${fmtAgo(last)}.`;
    switch (receiver.state) {
        case 'off':
            return `No token for alerts yet, so no tool can send any.${heard}`;
        case 'unknown':
            return 'There is a token for alerts, and no alert came yet.';
        case 'degraded':
            return `The last message could not be stored. The sender tries again.${heard}`;
        default:
            return heard.trim();
    }
}

/** When Tumult last found an alert that a connector reads. */
const lastRead = (alert: Alert): number => alert.confirmed_ns ?? alert.last_seen_ns;

/** How long an alert was open, as far as Tumult knows. */
export function alertOpenText(alert: Alert): string {
    if (alert.resolved_at_ns !== null)
        return `lasted ${fmtDuration(alert.resolved_at_ns - alert.started_at_ns)}`;
    if (alert.state === 'open') return 'still open';
    return `open when last read, ${fmtAgo(lastRead(alert))}`;
}

/** Why nobody can tell if an alert ended, and what to do; `null` for any other alert. */
export function notReadText(alert: Alert): { why: string; toDo: string } | null {
    if (alert.state !== 'unknown') return null;
    return {
        why: `It was open when Tumult last read it, ${fmtTs(lastRead(alert))}. The connector ${alert.connector} does not read the alerts of ${alert.environment} any more, so Tumult can not tell if it ended.`,
        toDo: `Look for it in ${sourceLabel(alert.source)}. To let Tumult read it again, put the connector back into the connectors file with alerts in its list read, and start tumultd again.`,
    };
}

/** The time to detect, in words: "fired 42.0s after the fault". */
export const detectedText = (afterNs: number): string =>
    `fired ${fmtDuration(afterNs)} after the fault`;

/** The first alert after the fault of a run. */
export function firstAlert(alerts: readonly Alert[]): Alert | null {
    const after = (alert: Alert) => alert.run?.detected_after_ns ?? Infinity;
    return alerts.reduce<Alert | null>(
        (first, alert) => (first === null || after(alert) < after(first) ? alert : first),
        null,
    );
}

/** The lines of `alertmanager.yml` that send every alert to the Tumult at `origin`. */
export const alertmanagerConfig = (origin: string): string => `route:
  routes:
    - receiver: tumult
      continue: true

receivers:
  - name: tumult
    webhook_configs:
      - url: ${origin}/api/alerts/alertmanager
        send_resolved: true
        max_alerts: 1000
        http_config:
          authorization:
            type: Bearer
            credentials_file: /etc/alertmanager/tumult-token
`;

/** The guide from an alert to a test. */
export const ALERT_TESTS_GUIDE_URL = 'https://tumult.rs/guides/alert-to-test.html';

/** What a person reads where no alert led to a test. */
export const NO_SUGGESTIONS =
    'No alert leads to a test yet. Tumult suggests one when an alert names a service that a registered experiment has as its target.';

/** The alerts of a suggestion on the page Alerts. */
export function alertsHref(service: string, environment: string): string {
    return `/alerts?${new URLSearchParams({ range: '30d', service, environment })}`;
}

/** The suggestion `id` on the page Resilience. */
export const suggestionHref = (id: string): string => `/resilience#${encodeURIComponent(id)}`;

const counted = (count: number, one: string): string[] =>
    count === 0 ? [] : [`${count} ${one}${count === 1 ? '' : 's'}`];

/** How many alerts and incidents came and when: "3 alerts and 1 incident, the last 5m ago". */
export function cameText(came: AlertSuggestion['alerts']): string {
    const last = fmtAgo(came.last_started_at_ns);
    const both = [...counted(came.alerts, 'alert'), ...counted(came.incidents, 'incident')];
    const one = came.alerts + came.incidents === 1;
    return `${both.join(' and ')}, ${one ? '' : 'the last '}${last}`;
}

/** The names of the alerts, as text: `"PaymentsDown" and 2 more names`. */
export function namesText({ names, more_names }: AlertSuggestion['alerts']): string {
    const quoted = names.map((name) => `“${name}”`).join(', ');
    if (more_names === 0) return quoted;
    return `${quoted} and ${more_names} more ${more_names === 1 ? 'name' : 'names'}`;
}
