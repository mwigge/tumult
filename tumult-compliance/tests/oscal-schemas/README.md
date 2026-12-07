# OSCAL 1.2.1 JSON schemas

The tests of the DORA catalogue and of the DORA results check the OSCAL
exports against these files, with no network. They are the release assets
of OSCAL v1.2.1 of NIST, copied as they are.

| File | Source | SHA-256 |
|---|---|---|
| `oscal_catalog_schema.json` | https://github.com/usnistgov/OSCAL/releases/download/v1.2.1/oscal_catalog_schema.json | `c0ae626d6bafe318db68692152d0cbbebf29ba7226b1596a5513cc5d1754504d` |
| `oscal_profile_schema.json` | https://github.com/usnistgov/OSCAL/releases/download/v1.2.1/oscal_profile_schema.json | `3b92e83ef9043af573ca81a451f899adf6855440b0974fb448b9c635fead7983` |
| `oscal_assessment-results_schema.json` | https://github.com/usnistgov/OSCAL/releases/download/v1.2.1/oscal_assessment-results_schema.json | `4f9e277a177adbcca9527612ce450a33dc6096773fa229d413d801d196c61985` |

Downloaded on 2026-12-07. A test reads the digests in this table and fails
when a file no longer has its digest.

## Licence

The National Institute of Standards and Technology (NIST) made these files.
They are in the public domain in the United States and are made available
worldwide under CC0 1.0 (https://github.com/usnistgov/OSCAL/blob/v1.2.1/LICENSE.md).

## Rules the schemas do not hold

The OSCAL metaschema holds rules that the JSON schemas do not, such as the
names a part may have and the ids that must be unique. The tests check the
rules the exports touch by hand.
