# tumult-core

The engine of Tumult: it parses an experiment, runs it, judges the steady
state and writes the journal.

## Key types

| Item | What it does |
|---|---|
| `Experiment` | A parsed experiment definition |
| `Hypothesis` | The steady-state probes and their tolerances |
| `run_experiment` | Runs an experiment and returns its journal |
| `Journal` | The record of a run, written as TOON |

## Use it from Rust

```rust
use std::collections::HashMap;
use std::sync::Arc;
use tumult_core::controls::ControlRegistry;
use tumult_core::engine::parse_experiment;
use tumult_core::runner::{run_experiment, ActivityExecutor, RunConfig};
use tumult_core::tool_policy::ToolPolicy;
use tumult_exec::ProviderExecutor;

let experiment = parse_experiment(&std::fs::read_to_string("experiment.toon")?)?;
let policy = Arc::new(ToolPolicy::without_file());
let executor: Arc<dyn ActivityExecutor> =
    Arc::new(ProviderExecutor::new(policy.clone(), HashMap::new()));
let controls = Arc::new(ControlRegistry::new());
let journal = run_experiment(&experiment, &executor, &controls, &RunConfig::new(policy))?;
```

`ToolPolicy::without_file` is the policy of no policy file: the run starts
only the tools Tumult provides.

The order of a run is in [Execution flow](../docs/guides/execution-flow.md).
