---
title: Functions and the register
parent: Read the evidence
grand_parent: Guides
nav_order: 2.1
summary: "Declare your functions, export B_06.01, import and reconcile the register of information"
---

# Functions and the register

The DORA score counts per business function, not per service. You declare
the functions in the org file. From them Tumult writes template B_06.01 of
the register of information (RoI), and it checks the RoI you file against
the peers your services really call.

![The function register and the register of information: the org file, the RoI package, the lake tables, the register in force, the reconciliation and the risk list](../images/3.0/diagrams/model-dora-register.svg)

## Declare your functions

The org file is `KRONIKA_ORG_FILE`, or `org.yaml` next to the lake file.
This whole file passes `tumult org check`. It is the critical function of
the demo:

```yaml
legal_entities:
  - lei: 529900T8BM49AURSDO55
    name: Demo Firm
    profile: simplified        # full or simplified
nodes:                         # the org units a function may name
  - {name: platform, kind: domain}
  - {name: compute, parent: platform}
functions:
  - id: cif-0001               # the ict.entity.id your telemetry carries
    name: Order processing
    tier: critical             # critical, important or other
    licensed_activities: [payment-services]
    impact: high               # low, medium, high or not_assessed
    roi_code: F1               # its code in your register of information
    last_assessed: 2026-11-30  # the day of its last assessment
    org_unit: platform/compute
    rto_s: 3600                # recovery time objective, in seconds
    rpo_s: 3600                # recovery point objective, in seconds
    services: ["api-worker*", order-archive]
```

| Field | Type | What it means | Example |
|---|---|---|---|
| `id` | text | The id of the function, and the `ict.entity.id` its telemetry carries | `cif-0001` |
| `name` | text | The name the page shows | `Order processing` |
| `lei` | text | Its legal entity. Needed when the file has more than one | `529900T8BM49AURSDO55` |
| `tier` | `critical`, `important`, `other` | Sets its weight in the score: 3, 2 or 1.5 | `critical` |
| `services` | list of globs | The services that run the function. `*` matches any run of characters | `["api-worker*", demo-postgres]` |
| `licensed_activities` | list of EBA codes or short names | The activity, column `c0020` of B_06.01. Short names: `payment-services` is `eba_TA:x28`, `supporting-function` is `eba_TA:x276` | `[payment-services]` |
| `impact` | `low`, `medium`, `high`, `not_assessed` | The impact of losing the function, column `c0100` | `high` |
| `reasons` | text, at most 300 characters | Why the function is critical or important. A warning above 255, the EBA length | `Customers cannot pay ...` |
| `roi_code` | `F` and a number | The code in your RoI tool, column `c0010`. One per legal entity | `F1` |
| `last_assessed` | `YYYY-MM-DD` | The day of its last assessment. With none, B_06.01 says never assessed | `2026-11-30` |
| `rto_s`, `rpo_s` | seconds, not negative | Recovery time and point objectives. B_06.01 rounds them up to hours | `3600` |
| `org_unit` | path of `nodes` | The org unit that owns it | `platform/compute` |
| `declared` | list of row ids | Rows you have a plan for. A declaration gives Designed, never more | `[dora.art28.8]` |
| `retired` | `true` | The function left. It leaves the score, the evidence pack and the Star Map | `true` |

On a legal entity, `entity_type` takes an EBA type of entity, by code such
as `eba_CT:x599` or by label such as `Investment firms`. With it, the check
warns when Annex II does not list an activity for that type.

- The daemon reads the file again every minute
  (`KRONIKA_REGISTER_RELOAD_INTERVAL`). A change needs no restart.
- A file with an error is refused as a whole, and the lake keeps the
  register it had. The page shows the state: `ok`, `stale`, `invalid` or
  `none`.
- Check a file first with `tumult org check`, or load it at once with
  `POST /api/org`. See [Star Map data](star-map-files.md#check-a-file-and-load-it-at-once).
- Each active function is also an entity on the [Star Map](star-map.md).
- Under `simplified`, Art. 16 and RTS 2024/1774 replace Arts. 5 to 15.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/dora-register-readiness.png, the reporting readiness panel of the DORA view for Demo Firm, with the RoI code column and the Download B_06.01 button. -->

## Export template B_06.01

Tumult writes your active functions as `b_06.01.csv`, the table of
functions in the RoI report package. It does not make the whole package:
the other tables hold contracts and providers, which Tumult does not keep.

```bash
tumult roi export demo/kronika/org.yaml --out b_06.01.csv
```

| Way | How |
|---|---|
| Krönika | **Download B_06.01** under reporting readiness in the DORA view |
| API | `GET /api/roi/b_06.01.csv?lei=<LEI>`, or `GET /api/dora/export/roi` |
| CLI | `tumult roi export <org file>`, or `tumult dora export roi` |

When the authority would reject the file, the export lists every fault and
writes nothing. A time rounded up to whole hours and a function never
assessed are warnings: the demo gets both. Each column, and the demo file
row by row, are in
[Exports: template B_06.01](dora-exports.md#template-b_0601).

## Import the register of information

Give Tumult the RoI you file with your authority: the report package zip,
the folder it unpacks to, or one table file such as `b_06.01.csv`.

```bash
tumult roi import roi-package.zip
tumult roi import b_06.01.csv --lei 529900T8BM49AURSDO55
```

The API is `POST /api/roi/imports?name=<file name>&lei=<LEI>` with the
file as the body. It needs the Operator role. Tumult reads each column by
its DPM code, so the order of the columns does not matter.

| Template | Lake table | What it holds | Not kept |
|---|---|---|---|
| B_06.01 | `roi_functions` | The functions | |
| B_05.01 | `roi_providers` | The ICT third-party service providers | Currency and annual cost (`c0090`, `c0100`) |
| B_02.02 | `roi_service_links` | The services that support each function | Notice periods and governing law (`c0100` to `c0120`) |
| B_07.01 | `roi_assessments` | The assessment of each service | |

Each file sent is one row of `roi_imports`:

| Column | Type | What it means |
|---|---|---|
| `import_id` | text | The id of the import. A file sent again keeps the id of its first import |
| `lei` | text | The legal entity. It must be in `legal_entities` of the org file |
| `ref_date` | date | The reference date of the package (`refPeriod`). A table file has none |
| `module` | text | The module of the package |
| `file_name`, `file_sha256` | text | The file, and its hash. The same hash for the same entity is a duplicate |
| `function_rows`, `provider_rows`, `service_link_rows`, `assessment_rows` | number | The rows of each template |
| `warnings_json` | JSON | What Tumult kept with a warning, such as an unknown EBA code |

Tumult keeps no personal data. A provider that is a person keeps no name.
A passport number, a national id, a code of an unknown type and each code
of a person are kept as a SHA-256 hash, so the tables still join. An email
address in a text is removed. The column `redacted` says when.

Tumult refuses a file it cannot read safely, and keeps nothing of it:

| Refused | Limit |
|---|---|
| Too big | More than 64 MiB, more than 64 files in the zip, more than 512 MiB unpacked |
| Unsafe path | A path outside the package, or a symbolic link |
| Not a DORA package | A file that is not part of one |
| Bad columns | A column the template does not have, a column given twice, a missing key column |
| Not text | A file that is not UTF-8 |

<!-- Screenshot to come: docs/images/3.1.2/screenshots/roi-import.png, tumult roi import of a test package: the rows of each template, the warnings and the register in force. -->

## The register in force

You can import more than one register for an entity. Tumult reads one of
them, the register in force:

1. Of the imports that hold B_05.01, the providers.
2. Of those, the one with the latest reference date. A package comes
   before a table file, which has no date.
3. Of those, the one you sent last. Send a package again to put it back in
   force.

| Import | Holds B_05.01 | `ref_date` | Sent | In force |
|---|---|---|---|---|
| `roi-2025.zip` | yes | 2025-12-31 | Jan 2026 | no: an older date |
| `roi-2026.zip` | yes | 2026-12-31 | Jan 2027 | **yes** |
| `b_06.01.csv` | no | none | Feb 2027 | no: no providers |

`tumult roi import` prints the register in force, and the API gives it in
`in_force`. To take a wrong import away, run `tumult roi remove <IMPORT ID>`
or `DELETE /api/roi/imports/<IMPORT ID>`. Tumult then picks the register in
force again from the imports left.

## Reconcile the register with what Tumult sees

An external peer on the [Star Map](star-map.md) is a technical endpoint,
such as a database or a vendor API. It is not a provider. So you say which
peers belong to which provider of B_05.01:

```yaml
providers:
  - code: 549300CLOUDPROVIDR38   # the provider code in B_05.01 (c0010)
    peers: [card-gateway, "*.stripe.com"]
own_peers: [payments-db]         # peers that are your own
```

Tumult takes each peer that an active function reaches in at most four
calls, and gives it one cover:

| Peer | Reached by | Cover | Why | Finding |
|---|---|---|---|---|
| `card-gateway` | `cif-0001` critical | `provider` | Bound to `549300CLOUDPROVIDR38`, which B_05.01 lists | none |
| `api.stripe.com` | `cif-0001` critical | `provider` | Matches `*.stripe.com` | none |
| `payments-db` | `cif-0001` critical | `own` | Listed in `own_peers` | none |
| `ledger-api` | `cif-0003` important | `not_in_register` | Nothing covers it | `peer_not_in_register`, high |

- A finding is high when a critical or important function reaches the
  peer, and medium otherwise. It shows in `GET /api/risks` and on the ext
  node of the Star Map.
- When you bound a peer to a provider that B_05.01 does not list, the
  finding says so, so you know which side to fix.
- A provider with no code or no peer, a code listed twice and an empty
  pattern are refused. Tumult never matches a peer to a provider by name
  alone.

```bash
tumult roi reconcile --lei 529900T8BM49AURSDO55
```

The API is `GET /api/roi/reconciliation?lei=<LEI>`. The row `dora.art28.3`
reads the same reconciliation. It is unknown until the first import, and
stays fresh for a year after the register in force was last sent. Open
findings show as risks; they do not lower the row.

<!-- Screenshot to come: docs/images/3.1.2/screenshots/roi-reconcile.png, tumult roi reconcile in a terminal: each peer with its functions and its cover, one peer not in the register. -->
