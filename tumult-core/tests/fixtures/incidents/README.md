# Incident report fixtures

Small sample files of the reports a financial entity sends to its competent
authority about a major ICT-related incident (DORA Art. 19). The tests read
them with the adapters in `tumult-core/src/compliance/incidents/adapters/`
and compare each result with the file in `tests/golden/incidents/`.

The files are made by hand from the published schemas. They hold no real
incident: the names, references and figures are made up, the LEIs are test
values with valid check digits, the mail address is on `example.com` and the
IP address is from a documentation range.

## Finansinspektionen, schema version 2

Finansinspektionen is the authority of Sweden.

Folder `fi-se-v2/`: one file per report, as the FI DORA schemas of version 2
(valid from 2026-10-19) describe it. The schemas are JSON Schema draft-07
with these `$id` values:

- `https://schemas.fi.se/esma/dora/v2/dora_initial_schema.json`
- `https://schemas.fi.se/esma/dora/v2/dora_intermediate_schema.json`
- `https://schemas.fi.se/esma/dora/v2/dora_final_schema.json`

Sources:

- Schemas and mapping files, in the zip files `1.-dora_initial_20260910.zip`,
  `2.-dora_intermediate_20260910.zip` and `3.-dora_final_20260910.zip`:
  https://www.fi.se/sv/rapportera/rapportera-i-fidac/scheman-och-tekniska-beskrivningar/
- What changed in version 2:
  https://www.fi.se/sv/publicerat/nyheter/2026/andringar-i-dora-incidentrapportering-i-fidac/

## CSSF, DICTIR v1.0.0

The CSSF is the authority of Luxembourg.

Folder `cssf-dictir-v1/`: the envelope of a DORA major incident report sent
to the CSSF over S3, with a header and up to three sections
(`initialNotification`, `intermediateReport`, `finalReport`). The schema is
JSON Schema 2020-12 with `$id` `https://cssf.lu/dictir-input`.

Sources:

- Schema:
  https://edesk.apps.cssf.lu/edesk-dashboard/docs/epi/jsonschema/v1_0_0/dictir-input-jsonschema-v1_0_0
- User guide (sections, reclassification, updates over S3):
  https://www.cssf.lu/wp-content/uploads/Major-ICT-related-Incident-Notification-User-Guide.pdf

## The template both map to

ITS (EU) 2025/302, Annex I and Annex II: the fields of the report, by number.
http://data.europa.eu/eli/reg_impl/2025/302/oj
