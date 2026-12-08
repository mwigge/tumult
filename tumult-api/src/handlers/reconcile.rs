//! The reconciliation of the register of information (DORA Art. 28(3)):
//! the register in force of each legal entity, the one the row of
//! Art. 28(3) reads, set against the external peers its functions reach
//! through the calls of a window (`tumult_compliance::dora::roi::reconcile`).
//!
//! `GET /api/roi/reconciliation` shows it, and the risk scan files each
//! peer the register does not cover as `peer_not_in_register`. Both read
//! the binding of the org file in force, so they say the same thing of a
//! peer. With no register imported, nothing is read of the spans.

use serde_json::{json, Value};
use tumult_compliance::dora::roi::reconcile::{self, Binding, Cover, PeerCover, Reconciliation};
use tumult_lake::Reader;
use tumult_risk::model::{FunctionTier, PeerNotInRegister};
use tumult_risk::rules::peer_risk_id;

use super::starmap::{self, Window};

/// The reconciliation of each legal entity of the register, or of `lei`
/// alone, that imported a register by `window.to_ns`. The peers are those
/// the active functions reach through the calls of `window`, in its
/// environments.
pub(super) fn reconciliations(
    reader: &Reader,
    window: &Window,
    binding: &Binding,
    lei: Option<&str>,
) -> Result<Vec<Reconciliation>, String> {
    let register = reader.ict_register().map_err(|e| e.to_string())?;
    let mut filed = Vec::new();
    for entity in &register.legal_entities {
        if lei.is_some_and(|lei| lei != entity.lei) {
            continue;
        }
        let imports = reader
            .roi_imports(Some(&entity.lei))
            .map_err(|e| e.to_string())?;
        filed.extend(reconcile::in_force(imports, window.to_ns));
    }
    if filed.is_empty() {
        return Ok(Vec::new());
    }
    let reach = starmap::functions_by_peer(reader, window, &register)?;
    filed
        .iter()
        .map(|import| {
            let providers = reader
                .roi_providers(&import.import.import_id)
                .map_err(|e| e.to_string())?;
            Ok(reconcile::reconcile(
                import,
                &providers,
                &register.functions,
                &reach,
                binding,
            ))
        })
        .collect()
}

/// The peers of `reconciled` that the register does not cover, as the
/// risk scan reads them.
pub(super) fn unregistered(reconciled: &[Reconciliation]) -> Vec<PeerNotInRegister> {
    reconciled
        .iter()
        .flat_map(|r| r.peers.iter().filter_map(move |peer| finding(r, peer)))
        .collect()
}

fn finding(reconciled: &Reconciliation, peer: &PeerCover) -> Option<PeerNotInRegister> {
    let Cover::NotInRegister { bound_to } = &peer.cover else {
        return None;
    };
    Some(PeerNotInRegister {
        peer: peer.peer.clone(),
        lei: reconciled.lei.clone(),
        import_id: reconciled.import_id.clone(),
        ref_date: reconciled.ref_date.map(|day| day.to_string()),
        functions: peer
            .functions
            .iter()
            .map(|f| FunctionTier {
                id: f.id.clone(),
                tier: f.tier.as_str().to_owned(),
            })
            .collect(),
        bound_to: bound_to.clone(),
    })
}

/// One reconciliation as the API gives it.
pub(super) fn to_json(reconciled: &Reconciliation) -> Value {
    let peers: Vec<Value> = reconciled
        .peers
        .iter()
        .map(|peer| peer_json(&reconciled.lei, peer))
        .collect();
    json!({
        "lei": reconciled.lei,
        "import_id": reconciled.import_id,
        "ref_date": reconciled.ref_date.map(|day| day.to_string()),
        "imported_at_ns": reconciled.imported_at_ns,
        "findings": reconciled.findings().count(),
        "peers": peers,
    })
}

fn peer_json(lei: &str, peer: &PeerCover) -> Value {
    let functions: Vec<Value> = peer
        .functions
        .iter()
        .map(|f| json!({ "id": f.id, "tier": f.tier.as_str() }))
        .collect();
    let mut out = json!({
        "peer": peer.peer,
        "cover": peer.cover.as_str(),
        "functions": functions,
    });
    match &peer.cover {
        Cover::Provider { code, name } => {
            out["provider"] = json!({ "code": code, "name": name });
        }
        Cover::Own => {}
        Cover::NotInRegister { bound_to } => {
            out["bound_to"] = json!(bound_to);
            out["risk_id"] = json!(peer_risk_id(&peer.peer, lei));
        }
    }
    out
}
