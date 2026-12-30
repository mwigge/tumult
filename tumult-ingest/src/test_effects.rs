//! What the steps of a test plan do, for a run queue that no API told: what
//! each step says of itself.

use std::sync::Arc;

use tumult_core::tool_policy::Place;
use tumult_core::types::ActivityType;

use tumult_ingest::alone::{Effect, EffectsOf, Part, StepEffect};

pub fn by_the_label() -> EffectsOf {
    Arc::new(|plan| {
        let says = |place| match place {
            Place::Method(at) => plan.method.get(at).map(|step| step.activity_type.clone()),
            Place::Rollback(at) => plan
                .rollbacks
                .get(at)
                .map(|step| step.activity_type.clone()),
            _ => None,
        };
        Place::providers_of(plan)
            .into_iter()
            .map(|(place, _)| {
                let acts = says(place) == Some(ActivityType::Action);
                let undoes = acts && matches!(place, Place::Rollback(_));
                let effect = if acts && !undoes {
                    Effect::Stays
                } else {
                    Effect::NoFault
                };
                StepEffect {
                    place,
                    effect,
                    in_the_method: effect,
                    undoes,
                    is_known: true,
                    part: Part::Counts,
                }
            })
            .collect()
    })
}
