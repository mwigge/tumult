"""Tumult lab kit: the parts every learning lab shares.

- `labkit.access`: the local access guard and the open health check.
- `labkit.sessions`: one memory-only session per browser.
- `labkit.runs`: the run lifecycle on disk, and Tumult in its own process group.
- `labkit.run_api`: the status, lesson and run routes.
- `labkit.manifest`: the lesson manifest, read and checked at start.
- `labkit.tutor`: the tutor hook; each lab brings its prompt and context.
- `labkit.shell`: the web shell assets at /kit.
- `labkit.table`: the lab table of the demo stack, with the standard library alone.
- `labkit.reset`: the soft reset that the Reset button of a lab page makes.
- `labkit.testing`: test helpers for a lab's compose file.
"""
