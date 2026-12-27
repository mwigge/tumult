---
title: Administration
parent: Krönika pages
grand_parent: Reference
nav_order: 8
summary: "The Events, Users, Webhooks and Login pages: what each answers and where its data comes from"
---

# Administration

These pages say who did what to the runs, who may sign in, where run
events go, and how you sign in.

![The data model of the administration pages: users, scopes, sessions and tokens, the run audit trail, webhooks, and the API of each page](../images/3.0/diagrams/model-kronika-admin.svg)

| Role | What it adds |
|---|---|
| Viewer | Reads every page but Users and Webhooks |
| Operator | Starts, stops and schedules runs, records manual evidence, makes reports |
| Approver | Approves runs, signs off manual records, decides on SLOs |
| Admin | Users, tokens, webhooks, allowed tests, break-glass, and every route the route table does not name |

Each role has all the rights of the roles above it in the table.

## Pages

### Events

Route `/events`. What happened to the runs, and who did it?

![Events](../images/3.0/screenshots/events.png)

| Part | What it shows | Data from |
|---|---|---|
| List | Run lifecycle events with their actor, newest first | `GET /api/events`; [`run_audit`, `runs`, `run_registry`](../operate/lake-tables.md#runs-the-daemon-starts) |
| Filter | One kind of event, kept in the URL: `/events?kind=failed` | `GET /api/events` |

- **API:** `GET /api/events`.

### Users

Route `/users`, for admins. Who may sign in, with which role and scopes?

![Users](../images/3.0/screenshots/users.png)

| Part | What it does | Data from |
|---|---|---|
| Accounts | Each user with role and environment scopes; add a user, change a role, set scopes, reset a password, disable | `GET /api/users`, `POST /api/users`, `POST /api/users/{id}/role`, `POST /api/users/{id}/scopes`, `POST /api/users/{id}/password`, `POST /api/users/{id}/disable`; [`users`, `user_env_scopes`](../operate/lake-tables.md#access-and-the-schema) |
| API tokens | Each token and what it is for: the API, agents (MCP), or the [alerts](../guides/receive-alerts.md) of one environment. A form for a new one, and revoke | `GET /api/tokens`, `POST /api/tokens`, `POST /api/tokens/{id}/revoke`; [`tokens`](../operate/lake-tables.md#access-and-the-schema) |

The environment scopes of a user are `env_scopes`, the name
`GET /api/users` shows. `POST /api/users` and `POST /api/users/{id}/scopes`
take `env_scopes`, and also `environments`, the older name. An empty list
means every environment:

```json
{"env_scopes": ["staging", "production"]}
```

- A new password ends the sessions and revokes the tokens of the user.
- A password has 12 characters or more, and the user changes it at the next
  sign in. In [the demo](../security-assessment.md#the-sign-in-of-the-demo) it
  may be short, and the user keeps it.
- Revoking a token id the lake does not have is a 404, as for a user.

- **API:** `GET /api/users`, `POST /api/users`,
  `POST /api/users/{id}/role`, `POST /api/users/{id}/scopes`,
  `POST /api/users/{id}/password`, `POST /api/users/{id}/disable`,
  `GET /api/tokens`, `POST /api/tokens`, `POST /api/tokens/{id}/revoke`.

### Webhooks

Route `/webhooks`, for admins. Where do run events go?

![Webhooks](../images/3.0/screenshots/webhooks.png)

| Part | What it does | Data from |
|---|---|---|
| Sinks | Each webhook; add, enable or disable, delete | `GET /api/webhooks`, `POST /api/webhooks`, `POST /api/webhooks/{id}/enable`, `POST /api/webhooks/{id}/delete`; [`webhooks`, `webhook_cursors`](../operate/lake-tables.md#runs-the-daemon-starts) |

- **What it sends:** one signed JSON `POST` for each run event. The body,
  the event names and how to check the signature are in
  [Webhooks](../operate/daemon-settings.md#webhooks).
- **Addresses:** a webhook may not reach loopback, private or link-local
  addresses, and it does not follow redirects. See
  [Webhook addresses](../operate/daemon-settings.md#webhook-addresses).

- **API:** `GET /api/webhooks`, `POST /api/webhooks`,
  `POST /api/webhooks/{id}/enable`, `POST /api/webhooks/{id}/delete`.

### Login

Route `/login`. Who are you? Sign in, and change the password at the first
sign in.

![Login](../images/3.0/screenshots/login.png)

| Part | What it does | Data from |
|---|---|---|
| Sign in | Starts a session. It needs no session of its own. In a new demo it says the name and the password | `POST /api/auth/login`; [`users`, `sessions`](../operate/lake-tables.md#access-and-the-schema) |
| Change password | At the first sign in, or when asked | `POST /api/auth/change-password`; `users`, `sessions`, `tokens` |

Where you go after you sign in:

| The link to the login page holds | You go to |
|---|---|
| A path of this site, such as `/runs?state=failed` | That page, with its filters |
| Two slashes at the start, a backslash, another site, or the login page | The Overview |

A password change ends every session of the user, this one too, and
revokes the API tokens of the user. So the page shows the sign-in form
again with a note. Sign in with the new password, and you go on to the
page you came from.

- **API:** `POST /api/auth/login`, `POST /api/auth/change-password`.
