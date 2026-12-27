---
title: What a browser is told
parent: Security
nav_order: 6
summary: "The headers the daemon sends with each page and report of Krönika, why, and what to change to frame it"
---

# What a browser is told

Krönika shows text that others wrote: names in a journal, errors, log
lines. The daemon tells the browser what a page may do, so such a text can
not run as a script. There is nothing to set.

```mermaid
flowchart LR
    accTitle: What the daemon tells a browser
    accDescr: The browser asks the daemon. Every answer says that the browser must not guess the type of a file. A page of Krönika also gets a policy that allows only the scripts and styles of Krönika. A report also gets a policy that runs no script and loads nothing.
    browser[Browser] --> daemon[Daemon]
    daemon --> every["Every answer:<br/>do not guess the type"]
    daemon --> page["A page of Krönika:<br/>only its own scripts and styles"]
    daemon --> report["A report:<br/>no script, nothing loaded"]
```

## The headers

| Answer | Header | What it does |
|---|---|---|
| Every answer | `X-Content-Type-Options: nosniff` | The browser does not guess the type of a file |
| Pages and reports | `Referrer-Policy: same-origin` | A link to another site does not tell it which page you came from |
| Pages and reports | `Content-Security-Policy` | See below |

## The policy of a page

| Directive | Value | Why |
|---|---|---|
| `default-src` | `'none'` | What no line below allows is refused: fonts, media, plug-ins, workers |
| `script-src` | `'self'` and one hash | The scripts of Krönika, and the one start script in the page itself |
| `style-src-elem` | `'self'` | The style sheets of Krönika |
| `style-src` | `'self' 'unsafe-inline'` | The charts and their tips set `style` attributes |
| `img-src`, `connect-src`, `frame-src`, `form-action` | `'self'` | Pictures, API calls, report previews and forms stay on this daemon |
| `base-uri` | `'none'` | No text can move the links of the page |
| `frame-ancestors` | `'none'` | No site can show Krönika in a frame |

The daemon takes the hash from the page it serves, at each request. So it
always fits the web UI that is in the binary.

## The policy of a report

A report is one file with its styles and drawings in it. The daemon sends
it with `default-src 'none'`, `style-src 'unsafe-inline'` and `sandbox`: no
script runs and nothing is loaded. Only Krönika itself may frame it, for the
preview.

A report on your disk has no header, so the file holds a policy too. The
report of `tumult report` draws its charts with a script. Its policy names
that one script by its hash.

## Behind a proxy

| You want to | Do this |
|---|---|
| Put a proxy with TLS in front | Nothing. `'self'` is the address the browser uses |
| Change the pages in the proxy, such as add a script | Do not: the browser refuses the script. A changed start script no longer has its hash |
| Add a policy of your own in the proxy | You can. The browser then keeps to both |
| Show Krönika in a frame of another page | Let the proxy replace `frame-ancestors 'none'` with the address of that page, and keep the rest of the policy |

A frame works only when both pages are on one site, such as
`wiki.example.com` and `kronika.example.com`. The session cookie is
`SameSite=Strict`, so a browser does not send it in the frame of another
site, and Krönika asks to sign in. In a frame, the preview of a report
stays empty: open the report in its own tab.

With nginx, for the page `https://wiki.example.com`:

```nginx
map $upstream_http_content_security_policy $kronika_policy {
    "~^(?<rest>.*)frame-ancestors 'none'$" "${rest}frame-ancestors https://wiki.example.com";
    default $upstream_http_content_security_policy;
}

server {
    location / {
        proxy_pass http://127.0.0.1:4318;
        proxy_hide_header Content-Security-Policy;
        add_header Content-Security-Policy $kronika_policy always;
    }
}
```
