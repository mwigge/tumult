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

/// The open re-tests of every legal entity the caller may see in `envs`
/// (all when empty) as of `as_of_ns`.
pub(crate) fn open(
    reader: &Reader,
    as_of_ns: i64,
    envs: &[String],
    params: &HouseParams,
) -> Result<Vec<RetestDue>, String> {
    let request = Request {
        envs,
        lei: None,
        profile: None,
        as_of_ns,
        workloads: &[],
        proof_days: false,
    };
    let mut out = Vec::new();
    for loaded in load_entities(reader, request, params)? {
        let ctx = Ctx::new(&loaded.inputs, params);
        out.extend(gate::open_retests(&ctx).iter().map(due));
    }
    Ok(out)
}
