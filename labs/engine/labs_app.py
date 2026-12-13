"""The one app of the learn labs in the demo stack.

The home page at `/` starts a new learner on the Tour at `/tour/`, lists the
labs, such as the chaos lab at `/chaos/` and the performance lab at
`/perf/`, and links to Krönika. The labs image serves `labs_app:app` on
port 8000, which the stack publishes on 127.0.0.1:8088. One experiment runs
at a time across the labs.
"""

from agent.app import create_app as chaos_app
from labkit.kronika import Kronika
from labkit.shell import Lab, create_shell
from perflab.app import create_app as perf_app
from tour.app import create_app as tour_app

LABS = [
    Lab(
        path="tour",
        title="Tour",
        summary="Run your first experiment through tumult-mcp, step by step, "
        "and open it in Krönika.",
        make_app=lambda slot: tour_app(slot=slot),
        start=True,
    ),
    Lab(
        path="chaos",
        title="Chaos lab",
        summary="Turn on one fault of a small API and watch what changes.",
        make_app=lambda slot: chaos_app(slot=slot),
    ),
    Lab(
        path="perf",
        title="Performance lab",
        summary="Put a small shop under load with oha, and read p95, p99, "
        "capacity and a fault in the numbers.",
        make_app=lambda slot: perf_app(slot=slot),
    ),
]

KRONIKA = Kronika.from_env()

app = create_shell(LABS, kronika_url=KRONIKA.public_url if KRONIKA else None)
