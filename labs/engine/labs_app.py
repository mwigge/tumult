"""The one app of the learn labs in the demo stack.

The home page at `/` lists the labs, and the chaos lab answers at
`/chaos/`. The labs image serves `labs_app:app` on port 8000, which the
stack publishes on 127.0.0.1:8088. One experiment runs at a time across
the labs.
"""

from agent.app import create_app as chaos_app
from labkit.shell import Lab, create_shell

LABS = [
    Lab(
        path="chaos",
        title="Chaos lab",
        summary="Turn on one fault of a small API and watch what changes.",
        make_app=lambda slot: chaos_app(slot=slot),
    ),
]

app = create_shell(LABS)
