//! The re-tests after a change that are still open, as the risk scan and
//! the CI gate read them (`tumult_compliance::dora::gate`).
//!
//! Both read every legal entity of the register the caller may see, the
//! way `GET /api/dora` scores one of them, so a finding, a gate answer and
//! the DORA view say the same thing about a function.

use tumult_compliance::dora::coverage::Ctx;
use tumult_compliance::dora::gate::{self, OpenRetest};
use tumult_compliance::dora::loader::{self, LoadError, Loaded, Request};
use tumult_compliance::dora::HouseParams;
use tumult_lake::Reader;
use tumult_risk::{ChangeSeen, RetestDue};

/// Every legal entity of the register the caller may see, loaded as
/// `request` asks, in the order of the register. With none registered,
/// the one stand-in the DORA view scores.
pub(crate) fn load_entities(
    reader: &Reader,
    request: Request<'_>,
    params: &HouseParams,
) -> Result<Vec<Loaded>, String> {
    let register = reader.ict_register().map_err(|e| e.to_string())?;
    if register.legal_entities.is_empty() {
        let loaded = loader::load(reader, request, params).map_err(|e| e.to_string())?;
        return Ok(vec![loaded]);
    }
    let mut entities = Vec::new();
    for entity in &register.legal_entities {
        let one = Request {
            lei: Some(&entity.lei),
            ..request
        };
        match loader::load(reader, one, params) {
            Ok(loaded) => entities.push(loaded),
            // A caller scoped to environments where the entity has no
            // function: the entity is not the caller's to read.
            Err(LoadError::UnknownLei(_)) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(entities)
}

/// One open re-test as the risk scan and the gate show it.
pub(crate) fn due(open: &OpenRetest<'_>) -> RetestDue {
    let retest = &open.retest;
    RetestDue {
        function: open.function.id.clone(),
        tier: open.function.tier.as_str().to_owned(),
        requirement: open.requirement.id.to_owned(),
        cite: open.requirement.cite.to_owned(),
        environment: retest.environment.map(str::to_owned),
        kinds: open.kinds.iter().map(|k| (*k).to_owned()).collect(),
        changes: retest
            .changes
            .iter()
            .map(|c| ChangeSeen {
                id: c.id.clone(),
                service: c.service.clone(),
                version: c.version.clone(),
                previous: c.previous.clone(),
                at_ns: c.at_ns,
                origin: c.origin.as_str().to_owned(),
                reference: c.reference.clone(),
            })
            .collect(),
        asked_at_ns: retest.asked_at_ns,
        due_at_ns: retest.due_at_ns,
        state: retest.state.as_str().to_owned(),
    }
}

/// The load of every function the caller may see in `envs` (all when
/// empty) as of `as_of_ns`.
fn request(envs: &[String], as_of_ns: i64) -> Request<'_> {
    Request {
        envs,
        lei: None,
        profile: None,
        as_of_ns,
        workloads: &[],
        proof_days: false,
    }
}

/// The open re-tests of every legal entity the caller may see in `envs`
/// (all when empty) as of `as_of_ns`.
pub(crate) fn open(
    reader: &Reader,
    as_of_ns: i64,
    envs: &[String],
    params: &HouseParams,
) -> Result<Vec<RetestDue>, String> {
    let mut out = Vec::new();
    for loaded in load_entities(reader, request(envs, as_of_ns), params)? {
        let ctx = Ctx::new(&loaded.inputs, params);
        out.extend(gate::open_retests(&ctx).iter().map(due));
    }
    Ok(out)
}

/// For each of `targets`, a target system and its environment, the open
/// re-test that a DR test of it answers (`gate::dr_retest`), as of
/// `as_of_ns` in `envs` (all when empty). The first legal entity with a
/// function behind the target answers, as the gate reads one.
pub(crate) fn for_dr_targets(
    reader: &Reader,
    as_of_ns: i64,
    envs: &[String],
    params: &HouseParams,
    targets: &[(&str, Option<&str>)],
) -> Result<Vec<Option<RetestDue>>, String> {
    let mut found: Vec<Option<RetestDue>> = vec![None; targets.len()];
    for loaded in load_entities(reader, request(envs, as_of_ns), params)? {
        let open = gate::open_retests(&Ctx::new(&loaded.inputs, params));
        for (slot, (system, environment)) in found.iter_mut().zip(targets) {
            if slot.is_none() {
                *slot = gate::dr_retest(&open, &loaded.inputs, system, *environment).map(due);
            }
        }
    }
    Ok(found)
}
