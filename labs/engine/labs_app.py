"""The one app of the learn labs in the demo stack.

The home page at `/` starts a new learner on the Tour at `/tour/`, lists the
labs, such as the chaos lab at `/chaos/`, and links to Krönika. The labs
image serves `labs_app:app` on port 8000, which the stack publishes on
127.0.0.1:8088. One experiment runs at a time across the labs.
"""

from agent.app import create_app as chaos_app
from labkit.kronika import Kronika
from labkit.shell import Lab, create_shell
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
        summary="Predict what one fault of a small API does, turn it on, "
        "and see if you were right.",
        make_app=lambda slot: chaos_app(slot=slot),
    ),
]

KRONIKA = Kronika.from_env()

app = create_shell(LABS, kronika_url=KRONIKA.public_url if KRONIKA else None)
