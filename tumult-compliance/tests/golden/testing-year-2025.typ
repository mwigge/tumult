#set page(
  paper: "a4",
  margin: (top: 20mm, bottom: 20mm, left: 18mm, right: 18mm),
  header: context [
    #text(size: 7.5pt, fill: luma(110))[#smallcaps[Testing year 2025: Ledger] #h(1fr) Internal]
    #v(2pt)
    #line(length: 100%, stroke: 0.5pt + luma(200))
  ],
  footer: context [
    #text(size: 7.5pt, fill: luma(110))[KRK\-R6\-20270115\-bddded #h(1fr) Page #counter(page).display("1 of 1", both: true)]
  ],
)
#set text(font: "Inter", size: 10.5pt, lang: "en")
#set par(justify: true, leading: 0.6em)
#show heading: set text(font: "Source Serif 4", weight: "regular")
#show heading.where(level: 1): set text(size: 16pt)
#show heading.where(level: 2): set text(size: 12.5pt)
#show heading.where(level: 3): set text(size: 11pt)
#text(size: 9pt, weight: "bold", tracking: 0.3em)[KRÖNIKA]
#v(6pt)
#line(length: 100%, stroke: 1.2pt + rgb("#0072B2"))
#v(96pt)
#box(stroke: 0.6pt + luma(110), radius: 9pt, inset: (x: 9pt, y: 3.5pt))[#text(size: 7.5pt, tracking: 0.18em, fill: luma(70))[#smallcaps[Internal]]]
#v(16pt)
#text(font: "Source Serif 4", size: 27pt)[Testing year 2025: Ledger]
#v(12pt)
#text(size: 12pt, fill: luma(80))[R6 · Testing year report]
#v(8pt)
#text(size: 11.5pt, weight: "semibold")[Reporting period: 2025\-01\-01 – 2025\-12\-31]
#v(1fr)
#table(
  columns: (30%, 70%),
  stroke: none,
  inset: (x: 0pt, y: 5.5pt),
  table.hline(stroke: 0.8pt + luma(140)),
  [#text(size: 8.5pt, fill: luma(100))[#smallcaps[Document]]], [#text(size: 10pt)[KRK\-R6\-20270115\-bddded]],
  table.hline(stroke: 0.5pt + luma(215)),
  [#text(size: 8.5pt, fill: luma(100))[#smallcaps[Version]]], [#text(size: 10pt)[\{version\}]],
  table.hline(stroke: 0.5pt + luma(215)),
  [#text(size: 8.5pt, fill: luma(100))[#smallcaps[Generated]]], [#text(size: 10pt)[2027\-01\-15 00:00 UTC]],
  table.hline(stroke: 0.5pt + luma(215)),
  [#text(size: 8.5pt, fill: luma(100))[#smallcaps[Data as of]]], [#text(size: 10pt)[2025\-12\-31]],
  table.hline(stroke: 0.5pt + luma(215)),
  [#text(size: 8.5pt, fill: luma(100))[#smallcaps[Period]]], [#text(size: 10pt)[2025\-01\-01 – 2025\-12\-31]],
  table.hline(stroke: 0.5pt + luma(215)),
  [#text(size: 8.5pt, fill: luma(100))[#smallcaps[Function]]], [#text(size: 10pt)[Ledger (cif\-0001)]],
  table.hline(stroke: 0.5pt + luma(215)),
  [#text(size: 8.5pt, fill: luma(100))[#smallcaps[Year]]], [#text(size: 10pt)[2025]],
  table.hline(stroke: 0.5pt + luma(215)),
)
#pagebreak()

#v(6pt)
= Testing year 2025


This report lists the tests of Ledger (cif\-0001), a critical function of Demo Bank (LEI 529900T8BM49AURSDO55), from 2025\-01\-01 to 2025\-12\-31, UTC: the runs and the verified manual records the DORA score binds to the function, as GET \/api\/dora?year\=2025 scores them. It is an annex for the yearly report to the management body (DORA Art. 13(5), RTS 2024\/1774 Art. 25). It gives numbers and the ids behind them. It is not a compliance verdict.


#grid(
  columns: (1fr, 1fr, 1fr),
  gutter: 10pt,
  block(
    width: 100%,
    stroke: 0.5pt + luma(210),
    radius: 3pt,
    inset: (x: 10pt, y: 8pt),
  )[
    #text(size: 7.5pt, fill: luma(100), tracking: 0.08em)[#smallcaps[Tests]]
    #v(3pt)
    #text(size: 16pt, weight: "bold")[4]
  ],
  block(
    width: 100%,
    stroke: 0.5pt + luma(210),
    radius: 3pt,
    inset: (x: 10pt, y: 8pt),
  )[
    #text(size: 7.5pt, fill: luma(100), tracking: 0.08em)[#smallcaps[Rows without evidence]]
    #v(3pt)
    #text(size: 16pt, weight: "bold")[38]
  ],
  block(
    width: 100%,
    stroke: 0.5pt + luma(210),
    radius: 3pt,
    inset: (x: 10pt, y: 8pt),
  )[
    #text(size: 7.5pt, fill: luma(100), tracking: 0.08em)[#smallcaps[Findings opened]]
    #v(3pt)
    #text(size: 16pt, weight: "bold")[1]
  ],
  block(
    width: 100%,
    stroke: 0.5pt + luma(210),
    radius: 3pt,
    inset: (x: 10pt, y: 8pt),
  )[
    #text(size: 7.5pt, fill: luma(100), tracking: 0.08em)[#smallcaps[Findings closed]]
    #v(3pt)
    #text(size: 16pt, weight: "bold")[1]
  ],
  block(
    width: 100%,
    stroke: 0.5pt + luma(210),
    radius: 3pt,
    inset: (x: 10pt, y: 8pt),
  )[
    #text(size: 7.5pt, fill: luma(100), tracking: 0.08em)[#smallcaps[Re\-tests]]
    #v(3pt)
    #text(size: 16pt, weight: "bold")[1]
  ],
)

== Tests by kind


#[
#set par(justify: false)
#set text(hyphenate: false)
#table(
  columns: (1.5fr, 1fr, 1fr, 1fr),
  stroke: none,
  inset: (x: 6pt, y: 4.5pt),
  align: (left, right, right, right),
  table.hline(stroke: 0.8pt + luma(140)),
  table.header(
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Kind]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Runs]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Manual records]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Total]]],
  ),
  table.hline(stroke: 0.5pt + luma(200)),
  [chaos],
  [#text(number-width: "tabular")[2]],
  [#text(number-width: "tabular")[0]],
  [#text(number-width: "tabular")[2]],
  [dr],
  [#text(number-width: "tabular")[2]],
  [#text(number-width: "tabular")[0]],
  [#text(number-width: "tabular")[2]],
  table.hline(stroke: 0.8pt + luma(140)),
)
]

== Tests


#[
#set par(justify: false)
#set text(hyphenate: false)
#table(
  columns: (1fr, 2.2fr, 0.8fr, 1.1fr, 2fr),
  stroke: none,
  inset: (x: 6pt, y: 4.5pt),
  align: (left, left, left, left, left),
  table.hline(stroke: 0.8pt + luma(140)),
  table.header(
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Date]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Test]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Kind]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Source]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Id]]],
  ),
  table.hline(stroke: 0.5pt + luma(200)),
  [2025\-01\-01],
  [ledger pod kill],
  [chaos],
  [run],
  [r\-2025\-a],
  [2025\-06\-01],
  [ledger zone loss],
  [dr],
  [run],
  [r\-2025\-b],
  [2025\-06\-15],
  [ledger zone loss],
  [dr],
  [run],
  [r\-2025\-c],
  [2025\-12\-31],
  [ledger pod kill],
  [chaos],
  [run],
  [r\-2025\-d],
  table.hline(stroke: 0.8pt + luma(140)),
)
]

== Service level objectives


Each active SLO that serves the function, read over its own window as of 2025\-12\-31: the share of good events, the error budget left and the test advice. Under each SLO are the tests of the year that named it, with the band of the test advice when the test started and the share of the error budget the test burned. The band says why the test ran then, and the budget burned says what it cost.


No active SLO serves the function, or none counted an event in its window, so there is nothing to show.


== Rows without evidence


Each row of the DORA requirement registry that binds the function and holds no run or record of the year. A row is unknown when the feed it reads is not connected.


#[
#set par(justify: false)
#set text(hyphenate: false)
#table(
  columns: (1.2fr, 3.6fr, 1fr),
  stroke: none,
  inset: (x: 6pt, y: 4.5pt),
  align: (left, left, left),
  table.hline(stroke: 0.8pt + luma(140)),
  table.header(
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Row]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Requirement]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[State]]],
  ),
  table.hline(stroke: 0.5pt + luma(200)),
  [Art. 5(2)],
  [Management body approves and oversees the ICT risk arrangements],
  [unknown],
  [Art. 6(5)],
  [ICT risk management framework reviewed and the review recorded],
  [unknown],
  [Art. 8(1)],
  [Business functions and their ICT assets classified and documented, reviewed at least yearly],
  [no evidence],
  [Art. 8(2)],
  [Sources of ICT risk, cyber threats and vulnerabilities identified; risk scenarios reviewed at least yearly],
  [unknown],
  [Art. 8(3)],
  [Risk assessed upon each major change in the network and information systems or the processes],
  [unknown],
  [Art. 8(4)],
  [Links and interdependencies of the ICT assets mapped from the observed topology],
  [unknown],
  [Art. 8(5)],
  [Processes dependent on ICT third\-party service providers identified and documented; interconnections with ICT third\-party service providers that support critical or important functions identified],
  [unknown],
  [Art. 8(6)],
  [Inventories of functions and assets updated periodically and upon each major change],
  [unknown],
  [Art. 8(7)],
  [Legacy ICT systems risk\-assessed at least yearly and before and after each new connection],
  [unknown],
  [Art. 9(1)],
  [ICT systems supporting the function are continuously monitored],
  [no evidence],
  [Art. 10(1)],
  [Single points of failure identified from the observed topology],
  [unknown],
  [Art. 10(2)],
  [Alert thresholds and criteria defined for the function],
  [unknown],
  [Art. 11(6)(a), substantive changes],
  [Continuity and recovery plans tested after a substantive change],
  [unknown],
  [Art. 11(6), second subparagraph],
  [Switchover between primary and redundant capacity tested yearly],
  [no evidence],
  [Art. 11(6)(b)],
  [Crisis communication plans tested],
  [no evidence],
  [Art. 11(7)],
  [Crisis management function established],
  [unknown],
  [Art. 11(8)],
  [Records of activities kept during disruption events],
  [unknown],
  [Art. 12(1)],
  [Backup policies and restoration procedures documented],
  [unknown],
  [Art. 12(2)],
  [Backup and restoration procedures tested periodically],
  [no evidence],
  [Art. 12(3)],
  [Restoration uses segregated systems],
  [unknown],
  [Art. 12(6)],
  [Recovery time and recovery point objectives declared and met],
  [no evidence],
  [Art. 12(7)],
  [Recovered data checked against its recovery point],
  [no evidence],
  [Art. 13(3)],
  [Lessons from incidents and threat\-led tests fed into the risk assessment],
  [unknown],
  [Art. 13(5)],
  [Yearly report to the management body],
  [unknown],
  [RTS 2024\/1774 Art. 9],
  [Capacity and performance of the ICT systems tested under load],
  [no evidence],
  [RTS 2024\/1774 Art. 25],
  [Continuity plan tests cover the required scenarios and content],
  [no evidence],
  [RTS 2024\/1774 Art. 26],
  [Response and recovery plans tested against each scenario of Art. 26(2)],
  [no evidence],
  [Art. 17(3)(a)],
  [Early warning indicators in place],
  [unknown],
  [Art. 18(1)],
  [ICT\-related incidents classified],
  [unknown],
  [Art. 19(4)(a)],
  [Initial notification of a major incident submitted],
  [unknown],
  [Art. 19(4)(b)],
  [Intermediate report of a major incident submitted],
  [unknown],
  [Art. 19(4)(c)],
  [Final report of a major incident submitted],
  [unknown],
  [Art. 24(1)],
  [Testing programme declared for the function],
  [no evidence],
  [Art. 24(3)],
  [Criticality assessed, so testing follows a risk\-based approach],
  [no evidence],
  [Art. 24(4)],
  [Tests undertaken by independent parties],
  [unknown],
  [Art. 28(2)],
  [Strategy on ICT third\-party risk adopted and reviewed],
  [unknown],
  [Art. 28(3)],
  [Register of information exported and reconciled],
  [unknown],
  [Art. 28(8)],
  [Exit plan tested],
  [no evidence],
  table.hline(stroke: 0.8pt + luma(140)),
)
]

== Findings


A finding is a test of the year that did not pass. A re\-test is a later test of the same experiment in the year. The first later passing test closes the finding.


#[
#set par(justify: false)
#set text(hyphenate: false)
#table(
  columns: (2.2fr, 0.8fr, 1fr, 0.8fr, 1fr),
  stroke: none,
  inset: (x: 6pt, y: 4.5pt),
  align: (left, left, left, right, left),
  table.hline(stroke: 0.8pt + luma(140)),
  table.header(
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Test]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Kind]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Date]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Re\-tests]]],
    [#text(size: 8.5pt, fill: luma(90))[#smallcaps[Closed on]]],
  ),
  table.hline(stroke: 0.5pt + luma(200)),
  [ledger zone loss],
  [dr],
  [2025\-06\-01],
  [#text(number-width: "tabular")[1]],
  [2025\-06\-15],
  table.hline(stroke: 0.8pt + luma(140)),
)
]

#v(6pt)
#text(size: 8pt, fill: luma(110))[Tumult experiments produce technical EVIDENCE toward the controls below. Passing experiments do not by themselves establish regulatory compliance or constitute a legal attestation; a compliance determination requires assessment by a qualified auditor against the official source text. Citations are dated (last\_verified) and must be re\-checked against the official source before relying on them.]

