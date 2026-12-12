# Register of information fixture

`package/` is a small register of information in the layout of an EBA report package for DORA (module `dora/4.0`). It was made by hand. It holds no real data: the firm, the providers, the person and the contracts are made up. The addresses are on `example.com`.

The tests of `tumult roi import` read it as a folder, and as a zip that the tests make from the folder.

## What it holds

| File | What |
|---|---|
| `META-INF/reportPackage.json` | The report package document type |
| `reports/report.json` | Extends the DORA 4.0 entry point |
| `reports/parameters.csv` | `entityID` `rs:529900T8BM49AURSDO55.IND` and `refPeriod` 2026-12-31 |
| `reports/FilingIndicators.csv` | The templates the package reports |
| `reports/b_01.01.csv` | A template Tumult does not keep |
| `reports/b_02.02.csv` | Two contracts, one with a person |
| `reports/b_05.01.csv` | Two providers: a firm and a person |
| `reports/b_06.01.csv` | Two functions |
| `reports/b_07.01.csv` | The assessment of one service |

## Sources

The layout and the codes follow the EBA material on the register of information:

- The EBA sample report package for DORA, in `sample_documents.zip`: https://www.eba.europa.eu/sites/default/files/2024-12/f4519b45-d6c2-4e7d-a8d4-4bee91a9c530/sample_documents.zip
- The EBA slides "Preparing plain csv reporting package for DORA": https://www.eba.europa.eu/sites/default/files/2025-01/1e5ffe22-64b2-4260-8fbf-8dcf095dfe4b/Preparing%20Plain%20csv%20reporting%20package%20for%20DORA.pdf
- The DPM 4.0 annotated table layout: https://www.eba.europa.eu/sites/default/files/2024-12/7ae0363a-ad3d-42d9-a192-34711416c039/annotated_templates.zip
- The list of possible values (3 March 2025): https://www.eba.europa.eu/sites/default/files/2025-03/213f539f-0742-44a8-8657-a5c4ecb0a202/List%20of%20possible%20values%20for%20all%20data%20fields%20with%20drop%20downs%20%28updated%203%20March%202025%29%20.xlsx
