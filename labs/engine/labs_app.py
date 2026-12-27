"""The one app of the learn labs in the demo stack.

The home page at `/` starts a new learner on the Tour at `/tour/`, lists the
labs, such as the chaos lab at `/chaos/`, the performance lab at `/perf/`,
the DR lab at `/dr/` and the resilience lab at `/resilience/`, and links to
Krönika. The labs image serves `labs_app:app` on
port 8000, which the stack publishes on 127.0.0.1:8088. One experiment runs
at a time across the labs.

The lab table (labs/labs.json, `LAB_TABLE` in the image) says which labs the
shell hosts, in which order and at which path. `HOSTED` is what the image
has for each lab of the table: its title, its summary and its app.
"""

import os
from dataclasses import replace
from functools import partial
from pathlib import Path

from agent.app import create_app as chaos_app
from drlab.app import create_app as dr_app
from labkit.kronika import Kronika, known_password
from labkit.reset import SoftReset
from labkit.shell import Lab, create_shell
from labkit.table import LabTable, load_table
from perflab.app import create_app as perf_app
from reslab.app import create_app as resilience_app
from tour.app import create_app as tour_app

TABLE = Path(
    os.environ.get("LAB_TABLE") or Path(__file__).resolve().parent.parent / "labs.json"
)

HOSTED = {
    "tour": Lab(
        path="tour",
        title="Tour",
        summary="Ask for your first run through tumult-mcp, step by step, "
        "and approve it in Krönika.",
        make_app=lambda slot: tour_app(slot=slot),
        start=True,
    ),
    "chaos": Lab(
        path="chaos",
        title="Chaos lab",
        summary="Predict what one fault of a small API does, turn it on, "
        "and see if you were right.",
        make_app=lambda slot: chaos_app(slot=slot),
    ),
    "perf": Lab(
        path="perf",
        title="Performance lab",
        summary="Put a small shop under load with oha, and read p95, p99, "
        "capacity, a fault and a regression between builds in the numbers.",
        make_app=lambda slot: perf_app(slot=slot),
    ),
    "dr": Lab(
        path="dr",
        title="DR lab",
        summary="Back up the orders database of a Postgres pair, lose it, "
        "restore it, and read the RTO and the RPO.",
        make_app=lambda slot: dr_app(slot=slot),
    ),
    "resilience": Lab(
        path="resilience",
        title="Resilience lab",
        summary="Put the shop under load while its database fails over or its "
        "payment provider gets slow, and read what the users saw.",
        make_app=lambda slot: resilience_app(slot=slot),
    ),
}


def labs_of(table: LabTable) -> list[Lab]:
    """The labs of the table, each at the path of its row, with the soft reset
    of its row for the Reset button of its page."""
    labs = []
    for row in table.labs:
        if row.id not in HOSTED:
            raise ValueError(
                f"The lab table names the lab {row.id}, and the labs image has "
                f"no such lab. The labs of the image: {', '.join(HOSTED)}."
            )
        reset = SoftReset(row.id, row.reset)
        labs.append(replace(HOSTED[row.id], path=row.path, reset=reset))
    return labs


KRONIKA = Kronika.from_env()

app = create_shell(
    labs_of(load_table(TABLE)),
    kronika_url=KRONIKA.public_url if KRONIKA else None,
    password=partial(known_password, KRONIKA) if KRONIKA else None,
)
