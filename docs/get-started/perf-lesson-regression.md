---
title: Catch a regression between builds
parent: The performance lab
grand_parent: Get started
nav_order: 6
summary: "Put the load of your baseline on a new build, and read what tumult perf says about it"
---

# Catch a regression between builds

The sixth lesson of [the performance lab](performance-lab.md). Four users
buy for 30 seconds on build 1.1.0: the same load as your baseline, on a
new build. Then `tumult perf` compares the two builds and gives its
verdict. You see that a build can keep every promise and still be slower.

You need the lesson [Load the shop during a fault](perf-lesson-fault.md)
done. The baseline of the comparison is your run of
[Measure a baseline](perf-lesson-baseline.md), on build 1.0.0.

## 1. Open the lesson

On <http://localhost:8088/perf/>, select **Catch a regression between
builds**. Under the description it says **Build 1.1.0** and **Compared with
build 1.0.0**. The run promises what the baseline promised: p95 at most
50 ms, at most 1 % failed checkouts, and at least 100 checkouts a second.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-regression.png,
the lesson with its promises and the build it is compared with. -->

## 2. Predict

Under **Predict first**: build 1.1.0 keeps every promise of your baseline,
but each checkout takes 26 ms, not 20. What does `tumult perf` say about
it? Choose one.

## 3. Run the lesson

Select **Run the lesson**. The run sets the shop to build 1.1.0, and oha
sends checkouts for 30 seconds. The experiment names the version it
measures (`target.version: "1.1.0"`), so Krönika keeps the run as a run of
build 1.1.0. The steps are **Set the build**, **Under load**, **Read the
journal** and **Compare the builds**. When the run ends, the shop is back
on build 1.0.0.

## 4. Read the numbers and the promises

The run panel shows about 150 checkouts a second and a p95 near 26 ms,
where your baseline had about 200 a second and 20 ms. **The promises,
judged** marks every promise met: p95 is far under 50 ms, and no checkout
failed. Tumult says the run completed.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-regression-numbers.png,
the promises of the run, all met. -->

## 5. Read the two builds side by side

**Two builds, side by side** shows the p95 of each build, from the runs
Krönika holds: build 1.0.0 near 20 ms and build 1.1.0 near 26 ms, with
the windows and the runs each rests on. Under them is the verdict of
`tumult perf`, **Regressed**, in words such as these:

```text
Build 1.1.0 is slower than build 1.0.0: its p95 is 26.4 ms, where build
1.0.0 had 20.4 ms. That is 6.0 ms more (+29.6 %), past the noise margin
of 1.0 ms. tumult perf exits 3: in a pipeline, this stops the release.
```

On a busy machine both numbers are higher, and the verdict is the same.
The promises did not see it: they catch a build that breaks. The
regression verdict catches a build that is slower. **Your prediction**
says whether you were right, and **Journal checks** says **Lesson done**.

<!-- Screenshot to come: docs/images/3.0/screenshots/perf-regression-verdict.png,
the two builds side by side and the verdict. -->

## 6. Run the command yourself

The panel shows the command the lab ran:

```bash
tumult perf shop --env lab --baseline 1.0.0 --candidate 1.1.0 --min-runs 1 --min-samples 10
```

`tumult perf` asks Krönika for the p95 of each window in the runs of each
build, and exits 3 for `regressed`, 4 for `inconclusive` and 0 when the
build passes. By default it wants 3 runs and 20 windows of each build. The
lab asks for one run of 15 windows, as the times of the shop are fixed
waits. For a real service, keep the default.

To run it from the `tumult` folder, point it at Krönika with the token in
`.env`:

```bash
export TUMULT_DAEMON_URL=http://localhost:14318
export TUMULT_DAEMON_TOKEN=<the value of KRONIKA_BOOTSTRAP_TOKEN in .env>
tumult perf shop --env lab --baseline 1.0.0 --candidate 1.1.0 --min-runs 1 --min-samples 10
```

Leave out `--min-runs 1 --min-samples 10`, and it says `inconclusive` and
exits 4: one run of each build is too little for its default. Run this
lesson and **Measure a baseline** two more times each, and it says
`regressed` with its default too.

## 7. See the builds in Krönika

Under **Saved in Krönika**, select **Open the Performance page**. Choose
**Baseline version** 1.0.0 and **Candidate version** 1.1.0. The page uses
the defaults of `tumult perf`, so it needs 3 runs of each build for a
verdict. See [Performance verdicts](../guides/performance-regression.md)
for how a verdict is made and how to gate a pipeline on it.

## Next

**Next lesson: Read your runs as DORA evidence** opens the last lesson,
[Read your runs as DORA evidence](perf-lesson-art9.md). It runs nothing:
you read your six runs in the DORA view of Krönika. Open your runs in
Krönika as `learner`, the user that sees the labs only:
[See your lab runs in Krönika](see-lab-runs-in-kronika.md).
