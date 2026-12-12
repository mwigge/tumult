"""The lessons of the Tour lab: the cards of the old control panel of the demo.

A lesson runs experiments of `demo/experiments` only, through tumult-mcp,
which mounts that folder at /demo/experiments. A lesson names each of its
experiments by its domain, such as `postgres` for `demo-postgres.toon`; a
browser never sends a path. `expect` is the status the journal of a run has
when the experiment goes as planned, as `demo/experiments/expectations.json`
says; a test keeps the two the same.

The analytics, compliance and ChaosGraph cards of the panel are pages of
Krönika now: lessons with links and no run.
"""

from dataclasses import dataclass

EXPERIMENTS_DIR = "/demo/experiments"
DISCOVER = "tumult_discover"
VALIDATE = "tumult_validate"
RUN = "tumult_run_experiment"
STEP_TITLES = {DISCOVER: "Discover", VALIDATE: "Validate", RUN: "Run"}


@dataclass(frozen=True)
class Experiment:
    """One experiment of `demo/experiments`, by its domain."""

    id: str
    title: str
    summary: str
    expect: str = "completed"

    @property
    def file(self) -> str:
        return f"demo-{self.id}.toon"

    @property
    def path(self) -> str:
        """The file as tumult-mcp sees it."""
        return f"{EXPERIMENTS_DIR}/{self.file}"


@dataclass(frozen=True)
class Link:
    """A page of Krönika: `path` under the address of Krönika."""

    title: str
    path: str
    summary: str


@dataclass(frozen=True)
class Lesson:
    """A lesson: the tools it calls in turn, the experiments a learner picks
    from (the first is the one it suggests), and the pages it links to."""

    id: str
    title: str
    summary: str
    learn: tuple[str, ...]
    steps: tuple[str, ...] = ()
    experiments: tuple[Experiment, ...] = ()
    links: tuple[Link, ...] = ()

    def experiment(self, experiment_id: str) -> Experiment | None:
        return next(
            (item for item in self.experiments if item.id == experiment_id), None
        )


POSTGRES = Experiment(
    "postgres",
    "Kill database connections",
    "Ends every connection to demo-postgres, then checks that it takes new ones.",
)
DOMAINS = (
    Experiment(
        "net",
        "Slow the network",
        "Puts a slow proxy in front of demo-app, then checks that requests still work.",
    ),
    POSTGRES,
    Experiment(
        "container",
        "Pause a container",
        "Pauses the database container for a moment, then checks that it comes back.",
    ),
    Experiment(
        "stress",
        "Load the CPU",
        "Puts CPU pressure on the demo-app container.",
    ),
    Experiment(
        "process",
        "Suspend a process",
        "Suspends and resumes the process of demo-app.",
    ),
    Experiment(
        "ssh",
        "Run a fault over SSH",
        "Runs a fault on the SSH server demo-sshd.",
    ),
    Experiment(
        "agentic",
        "Break an AI agent",
        "Runs a bundled fault against an AI agent. It calls no outside model.",
    ),
    Experiment(
        "timewarp-clock",
        "Move the clock",
        "Moves the clock past the end of a short token, then checks the token is refused.",
    ),
    Experiment(
        "timewarp-entropy",
        "Starve the random numbers",
        "Puts pressure on the random numbers, then checks that crypto still works.",
    ),
)
GUARD_HALT = Experiment(
    "guard-halt",
    "Halt on an unhealthy app",
    "Stops the database while a guard watches demo-app. The guard halts the run "
    "and the rollback brings the database back.",
    expect="halted",
)

LESSONS = (
    Lesson(
        "first-run",
        "Run your first experiment",
        "Ask Tumult what it can do, check one experiment, then run it. Each step "
        "is one call of a tool of tumult-mcp, as an AI agent makes it.",
        (
            "An AI agent drives Tumult with the same tools as this lesson.",
            "Tumult checks an experiment before any step of it runs.",
            "Each run is saved in Krönika, the web UI of Tumult.",
        ),
        steps=(DISCOVER, VALIDATE, RUN),
        experiments=(POSTGRES,),
    ),
    Lesson(
        "analyze",
        "Read your run in Krönika",
        "Krönika keeps every run. Find your run in the list, then see what the "
        "runs prove for DORA.",
        (
            "Each run of the tour is in Experiments, with its steps and journal.",
            "The DORA view counts the runs as evidence for Demo Firm.",
        ),
        links=(
            Link(
                "Experiments",
                "/experiments",
                "Every run, newest first. Your run is at the top.",
            ),
            Link(
                "DORA",
                "/scores?view=dora",
                "What the runs prove for the DORA rules of Demo Firm.",
            ),
        ),
    ),
    Lesson(
        "recommend",
        "Find what to test next",
        "The Star Map shows what the runs tested, the risks they found, and what "
        "each risk asks you to test next.",
        (
            "Each run adds what it tested to the map.",
            "A risk on the map recommends the next experiment.",
        ),
        links=(
            Link(
                "Star Map",
                "/starmap",
                "The map of the services, what was tested, and its risks.",
            ),
        ),
    ),
    Lesson(
        "domains",
        "Break one part of the demo",
        "Pick one fault from each part of the demo system, and run it.",
        (
            "Tumult has faults for the network, databases, containers, "
            "processes, hosts and AI agents.",
            "Each fault checks that the system recovers.",
        ),
        steps=(RUN,),
        experiments=DOMAINS,
    ),
    Lesson(
        "guardrail",
        "Watch a guardrail halt a run",
        "A guard watches the health of demo-app during the run. When it turns "
        "unhealthy, the guard halts the run and the rollback runs at once.",
        (
            "A guard stops an experiment that goes too far.",
            "This run is halted on purpose: halted is the result to expect.",
        ),
        steps=(RUN,),
        experiments=(GUARD_HALT,),
    ),
)
