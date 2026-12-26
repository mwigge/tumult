"""The lessons of the Tour lab: the cards of the old control panel of the demo.

A lesson asks for experiments of `demo/experiments` through tumult-mcp,
which mounts that folder at /demo/experiments and sends the file to the
daemon of Krönika. The daemon judges the run, a person approves it, and the
daemon runs it. The lesson From SLO to DORA asks for the worked example of
an SLO of the Krönika demo, from `demo/kronika/experiments`, which
tumult-mcp mounts at /demo/kronika. A
lesson names each of its experiments by an id, such as `postgres` for
`demo-postgres.toon`; a browser never sends a path. `expect` is the status
the journal of a run has when the experiment goes as planned, as the
`expectations.json` next to the file says; a test keeps the two the same.

The analytics, compliance and ChaosGraph cards of the panel are pages of
Krönika now: lessons with links and no run.
"""

from dataclasses import dataclass

EXPERIMENTS_DIR = "/demo/experiments"
KRONIKA_DIR = "/demo/kronika"
# The folders of the repository that tumult-mcp mounts, as it sees them.
MOUNTS = {EXPERIMENTS_DIR: "demo/experiments", KRONIKA_DIR: "demo/kronika"}
DISCOVER = "tumult_discover"
VALIDATE = "tumult_validate"
DRY_RUN = "tumult_dry_run"
SUBMIT = "tumult_submit_run"
STEP_TITLES = {
    DISCOVER: "Discover",
    VALIDATE: "Validate",
    DRY_RUN: "Dry run",
    SUBMIT: "Ask",
}
# The two calls that ask for a run: what the daemon says to it, then the
# request for exactly that plan.
ASK = (DRY_RUN, SUBMIT)
# The environment each run of the Tour names, as its file does.
ENVIRONMENT = "demo"
# Demo Firm, the legal entity of the demo (demo/kronika/org.yaml).
DEMO_FIRM = "529900T8BM49AURSDO55"
# The systems that a system of the demo needs to be healthy: the health of
# demo-app asks its database (demo/app/src/app.rs).
NEEDS = {"demo-app": ("demo-postgres",)}


def in_repo(path: str) -> str:
    """The file of the repository that tumult-mcp sees at `path`.

    Raises ValueError for a path outside the folders tumult-mcp mounts.
    """
    for mount, folder in MOUNTS.items():
        if path.startswith(f"{mount}/"):
            return folder + path.removeprefix(mount)
    raise ValueError(f"tumult-mcp does not mount {path}")


@dataclass(frozen=True)
class Experiment:
    """One experiment of the demo, by its id: `demo-<id>.toon` of
    `demo/experiments`, unless `name` and `folder` say otherwise. `targets`
    are the systems its file names."""

    id: str
    title: str
    summary: str
    targets: tuple[str, ...]
    expect: str = "completed"
    name: str | None = None
    folder: str = EXPERIMENTS_DIR

    @property
    def file(self) -> str:
        return self.name or f"demo-{self.id}.toon"

    @property
    def path(self) -> str:
        """The file as tumult-mcp sees it."""
        return f"{self.folder}/{self.file}"

    @property
    def systems(self) -> frozenset[str]:
        """The systems a run needs for itself: its targets, and what they
        need. Two runs that share one spoil each other."""
        needed = (system for target in self.targets for system in NEEDS.get(target, ()))
        return frozenset((*self.targets, *needed))


@dataclass(frozen=True)
class Link:
    """A page of Krönika: `path` under the address of Krönika."""

    title: str
    path: str
    summary: str


@dataclass(frozen=True)
class Lesson:
    """A lesson: the tools it calls in turn, the experiments a learner picks
    from (the first is the one it suggests), and the pages it links to.
    `advice` names the SLOs whose test advice the lesson reads from
    Krönika before the run, and `why` says what the advice decides."""

    id: str
    title: str
    summary: str
    learn: tuple[str, ...]
    steps: tuple[str, ...] = ()
    experiments: tuple[Experiment, ...] = ()
    links: tuple[Link, ...] = ()
    advice: tuple[str, ...] = ()
    why: str = ""

    def experiment(self, experiment_id: str) -> Experiment | None:
        return next(
            (item for item in self.experiments if item.id == experiment_id), None
        )


POSTGRES = Experiment(
    "postgres",
    "Kill database connections",
    "Ends every connection to demo-postgres, then checks that it takes new ones.",
    ("demo-postgres",),
)
DOMAINS = (
    Experiment(
        "net",
        "Slow the network",
        "Puts a slow proxy in front of demo-app, then checks that requests still work.",
        ("demo-app",),
    ),
    POSTGRES,
    Experiment(
        "container",
        "Pause a container",
        "Pauses the database container for a moment, then checks that it comes back.",
        ("demo-postgres",),
    ),
    Experiment(
        "stress",
        "Load the CPU",
        "Puts CPU pressure on the demo-app container.",
        ("demo-app",),
    ),
    Experiment(
        "process",
        "Suspend a process",
        "Suspends and resumes the process of demo-app.",
        ("demo-app",),
    ),
    Experiment(
        "ssh",
        "Run a fault over SSH",
        "Runs a fault on the SSH server demo-sshd.",
        ("demo-sshd",),
    ),
    Experiment(
        "agentic",
        "Break an AI agent",
        "Runs a bundled fault against an AI agent. It calls no outside model.",
        ("demo-agent", "demo-app"),
    ),
    Experiment(
        "timewarp-clock",
        "Move the clock",
        "Moves the clock past the end of a short token, then checks the token is refused.",
        ("demo-app",),
    ),
    Experiment(
        "timewarp-entropy",
        "Starve the random numbers",
        "Puts pressure on the random numbers, then checks that crypto still works.",
        ("demo-runner",),
    ),
)
GUARD_HALT = Experiment(
    "guard-halt",
    "Halt on an unhealthy app",
    "Stops the database while a guard watches demo-app. The guard halts the run "
    "and the rollback brings the database back.",
    ("demo-app", "demo-postgres"),
    expect="halted",
)
# The SLOs of the Krönika demo on /jobs of api-worker (demo/kronika/slos).
JOBS_AVAILABILITY = "api-worker-jobs-availability"
JOBS_LATENCY = "api-worker-jobs-latency"
JOBS_SLO = Experiment(
    "jobs-slo",
    "Freeze the job worker for 3 seconds",
    "Freezes api-worker while its probe reads the jobs it accepts. The objective "
    "names the SLO Jobs are accepted, so the run says what the freeze cost its "
    "budget.",
    ("api-worker",),
    name="api-worker-jobs-slo.toon",
    folder=f"{KRONIKA_DIR}/experiments",
)

LESSONS = (
    Lesson(
        "first-run",
        "Run your first experiment",
        "Ask Tumult what it can do, check one experiment, then ask for its run. "
        "Each step is one call of a tool of tumult-mcp, as an AI agent makes it. "
        "You approve the run in Krönika.",
        (
            "An AI agent asks for a run with the same tools as this lesson.",
            "The dry run says how risky a run is, and who approves it.",
            "The one who asks can not approve: a person does.",
            "Each run is saved in Krönika, the web UI of Tumult.",
        ),
        steps=(DISCOVER, VALIDATE, *ASK),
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
        "Pick one fault from each part of the demo system, and ask for its run.",
        (
            "Tumult has faults for the network, databases, containers, "
            "processes, hosts and AI agents.",
            "Each fault checks that the system recovers.",
        ),
        steps=ASK,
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
        steps=ASK,
        experiments=(GUARD_HALT,),
    ),
    Lesson(
        "slo-to-dora",
        "From SLO to DORA",
        "Read the error budget of two SLOs of api-worker, test the one that has "
        "budget to spend, and follow the run to the DORA evidence of Demo Firm.",
        (
            "The test advice of an SLO says how hard you may test it now: room, "
            "care, protect or freeze.",
            "The run keeps the band at its start and says what it cost the budget.",
            "The page of the SLO lists the run, and the DORA view of Demo Firm "
            "cites it under Art. 25.",
        ),
        steps=(VALIDATE, *ASK),
        experiments=(JOBS_SLO,),
        links=(
            Link(
                "the page of the SLO",
                f"/slos/{JOBS_AVAILABILITY}",
                "Its page lists each run that named it, with the band at the start "
                "and the budget the run burned.",
            ),
            Link(
                "DORA",
                f"/scores?view=dora&lei={DEMO_FIRM}",
                "Open Art. 25(1) of Demo Firm: its evidence lists your run.",
            ),
        ),
        advice=(JOBS_AVAILABILITY, JOBS_LATENCY),
        why="Jobs are accepted still has budget to spend, so a small fault on "
        "availability fits now. Jobs are accepted within 300 ms has almost "
        "none left, so a test of latency now would spend the rest. So you test "
        "availability now, and latency once its budget recovers.",
    ),
)
