//! The address of each fact: a stable `tumult://` URI. One table lists the
//! kinds; `resources/list`, `resources/templates/list` and `resources/read`
//! all follow it.

use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use rmcp::model::{Resource, ResourceTemplate};

/// What the address of every fact starts with.
const SCHEME: &str = "tumult://";

/// The format of every fact.
pub(crate) const FACT_MIME: &str = "application/json";

/// The longest name of one thing in an address, in characters.
const MAX_NAME_CHARS: usize = 200;

/// The longest id of a run or a `GameDay` that the API takes, in characters.
const MAX_ID_CHARS: usize = 100;

/// A name in an address keeps its letters, its digits and `-._~`. Every
/// other character is escaped, a `/` too: a name is one part of a path.
const ESCAPED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// `name` as one part of a path.
pub(super) fn escaped(name: &str) -> String {
    utf8_percent_encode(name, ESCAPED).to_string()
}

/// One fact with an address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// The faults a run may use, in short.
    FaultCatalog,
    /// The faults of one plugin, with the arguments of each.
    Faults(String),
    /// What the tool policy lets a run do, as far as a caller may know.
    ToolPolicy,
    /// The DR tests that are due.
    DrDue,
    /// Every `GameDay` with its latest and best score.
    GameDayBoard,
    /// The campaigns and scores of one `GameDay`.
    GameDayScoreboard(String),
    /// One open or accepted risk.
    Risk(String),
    /// What one run found.
    Run(String),
    /// One draft of an experiment with its reasons.
    Draft(String),
    /// One node of the Star Map with its details and its neighbours.
    StarNode(String),
}

/// A row of the table of the addresses.
struct Kind {
    /// The part after `tumult://`.
    host: &'static str,
    /// The name of the thing, when there is more than one.
    variable: Option<&'static str>,
    name: &'static str,
    description: &'static str,
}

/// Every kind of fact, in the order the lists show them.
const KINDS: &[Kind] = &[
    Kind {
        host: "fault-catalog",
        variable: None,
        name: "Fault catalog",
        description: "Every fault and probe a run may use, by domain, in short.",
    },
    Kind {
        host: "tool-policy",
        variable: None,
        name: "Tool policy",
        description: "What a step may run, and which faults an admin must allow first.",
    },
    Kind {
        host: "dr-due",
        variable: None,
        name: "DR tests due",
        description: "The targets whose DR test is due, overdue or was never done.",
    },
    Kind {
        host: "gameday-board",
        variable: None,
        name: "GameDay board",
        description: "Every GameDay with its id, its latest and its best score.",
    },
    Kind {
        host: "fault-catalog",
        variable: Some("plugin"),
        name: "Faults of a plugin",
        description: "The faults and probes of one plugin with their arguments.",
    },
    Kind {
        host: "risk",
        variable: Some("id"),
        name: "Risk",
        description: "One risk with its evidence. Ids come from tumult_risks.",
    },
    Kind {
        host: "run",
        variable: Some("id"),
        name: "Run",
        description: "What one run found. Ids come from tumult_run_findings.",
    },
    Kind {
        host: "draft",
        variable: Some("id"),
        name: "Draft",
        description: "A draft experiment with its reasons. Ids come from tumult_draft_experiment.",
    },
    Kind {
        host: "gameday-scoreboard",
        variable: Some("id"),
        name: "GameDay scoreboard",
        description: "The campaigns and scores of one GameDay. Ids are on the board.",
    },
    Kind {
        host: "starmap",
        variable: Some("node"),
        name: "Star Map node",
        description: "One node of the Star Map with its details and neighbours.",
    },
];

impl Place {
    /// The part after `tumult://`, and the name of the thing.
    fn parts(&self) -> (&'static str, Option<&str>) {
        match self {
            Self::FaultCatalog => ("fault-catalog", None),
            Self::Faults(plugin) => ("fault-catalog", Some(plugin)),
            Self::ToolPolicy => ("tool-policy", None),
            Self::DrDue => ("dr-due", None),
            Self::GameDayBoard => ("gameday-board", None),
            Self::GameDayScoreboard(id) => ("gameday-scoreboard", Some(id)),
            Self::Risk(id) => ("risk", Some(id)),
            Self::Run(id) => ("run", Some(id)),
            Self::Draft(id) => ("draft", Some(id)),
            Self::StarNode(id) => ("starmap", Some(id)),
        }
    }

    /// The row of this place in the table.
    fn kind(&self) -> Option<&'static Kind> {
        let (host, name) = self.parts();
        KINDS
            .iter()
            .find(|kind| kind.host == host && kind.variable.is_some() == name.is_some())
    }

    pub(crate) fn uri(&self) -> String {
        let (host, name) = self.parts();
        name.map_or_else(
            || format!("{SCHEME}{host}"),
            |name| format!("{SCHEME}{host}/{}", escaped(name)),
        )
    }

    /// Whether a client can read this place: the name in its address is one
    /// that [`Self::at`] and the source of the facts take.
    pub(super) fn can_be_read(&self) -> bool {
        let most = match self {
            Self::Run(_) | Self::Draft(_) | Self::GameDayScoreboard(_) => MAX_ID_CHARS,
            _ => MAX_NAME_CHARS,
        };
        self.parts()
            .1
            .is_none_or(|name| checked_name(name).is_ok() && name.chars().count() <= most)
    }

    /// The place as a resource. Its name says the kind of the thing and
    /// nothing of the thing itself, which may be a text from outside.
    pub(crate) fn resource(&self) -> Resource {
        let resource = Resource::new(self.uri(), self.kind().map_or("", |kind| kind.name))
            .with_mime_type(FACT_MIME);
        match self.kind() {
            // A link beside an answer needs no description.
            Some(kind) if kind.variable.is_none() => resource.with_description(kind.description),
            _ => resource,
        }
    }

    /// The address of every fact there is one of.
    fn only_ones() -> [Self; 4] {
        [
            Self::FaultCatalog,
            Self::ToolPolicy,
            Self::DrDue,
            Self::GameDayBoard,
        ]
    }

    /// The place at `uri`. `None` when `uri` is not the address of a fact:
    /// it may be a file of the workspace.
    ///
    /// # Errors
    ///
    /// Returns why the name in the address of a fact is not taken.
    pub(crate) fn at(uri: &str) -> Result<Option<Self>, String> {
        let Some(rest) = uri.strip_prefix(SCHEME) else {
            return Ok(None);
        };
        if let Some(place) = Self::only_ones().into_iter().find(|p| p.parts().0 == rest) {
            return Ok(Some(place));
        }
        let Some((host, name)) = rest.split_once('/') else {
            return Ok(None);
        };
        let make: fn(String) -> Self = match host {
            "fault-catalog" => Self::Faults,
            "gameday-scoreboard" => Self::GameDayScoreboard,
            "risk" => Self::Risk,
            "run" => Self::Run,
            "draft" => Self::Draft,
            "starmap" => Self::StarNode,
            _ => return Ok(None),
        };
        // Escaped, a `/` is part of a name; written out, it is a second one.
        if name.contains('/') {
            return Err("the address of a fact has one name, with each `/` as %2F".to_string());
        }
        let name = percent_decode_str(name)
            .decode_utf8()
            .map_err(|_| "the name in the address is not UTF-8".to_string())?;
        checked_name(&name).map(|name| Some(make(name.to_string())))
    }
}

/// `name` when it can name one thing in a path of the daemon.
///
/// # Errors
///
/// Returns why it can not.
pub(super) fn checked_name(name: &str) -> Result<&str, String> {
    if name.is_empty() {
        return Err("the id is empty".to_string());
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(format!("the id is over {MAX_NAME_CHARS} characters"));
    }
    // A URL reads these two as a way up, escaped too.
    if matches!(name, "." | "..") || name.chars().any(char::is_control) {
        return Err("this is not an id".to_string());
    }
    Ok(name)
}

/// The facts there is one of, as `resources/list` shows them.
pub(crate) fn fixed_resources() -> Vec<Resource> {
    Place::only_ones().iter().map(Place::resource).collect()
}

/// The facts there are more of, as `resources/templates/list` shows them.
pub(crate) fn templates() -> Vec<ResourceTemplate> {
    KINDS
        .iter()
        .filter_map(|kind| {
            let uri = format!("{SCHEME}{}/{{{}}}", kind.host, kind.variable?);
            Some(
                ResourceTemplate::new(uri, kind.name)
                    .with_description(kind.description)
                    .with_mime_type(FACT_MIME),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_can_be_read_when_the_source_takes_its_name() {
        let name = |chars: usize| "\u{4e00}".repeat(chars);
        for (place, can) in [
            (Place::DrDue, true),
            (Place::Run(name(100)), true),
            (Place::Run(name(101)), false),
            (Place::GameDayScoreboard(name(101)), false),
            (Place::Draft(name(101)), false),
            (Place::StarNode(name(200)), true),
            (Place::StarNode(name(201)), false),
            (Place::Risk(String::new()), false),
        ] {
            assert_eq!(place.can_be_read(), can, "{place:?}");
        }
    }

    /// One place of each kind, each with a name that needs its escapes.
    fn one_of_each() -> Vec<Place> {
        let name = || "svc:prod/a b%2F|å".to_string();
        vec![
            Place::FaultCatalog,
            Place::ToolPolicy,
            Place::DrDue,
            Place::GameDayBoard,
            Place::Faults(name()),
            Place::Risk(name()),
            Place::Run(name()),
            Place::Draft(name()),
            Place::GameDayScoreboard(name()),
            Place::StarNode(name()),
        ]
    }

    #[test]
    fn the_address_of_each_fact_leads_back_to_it() {
        let places = one_of_each();
        assert_eq!(places.len(), KINDS.len());
        for (place, kind) in places.iter().zip(KINDS) {
            let uri = place.uri();
            assert_eq!(Place::at(&uri), Ok(Some(place.clone())), "{uri}");
            assert_eq!(place.resource().name, kind.name, "{uri}");
            assert_eq!(place.resource().uri, uri);
        }
        assert_eq!(
            Place::Run("a/b".into()).uri(),
            "tumult://run/a%2Fb",
            "a name is one part of the address"
        );
    }

    #[test]
    fn a_fact_there_is_one_of_says_what_it_is_and_a_link_to_one_of_many_does_not() {
        for (place, kind) in one_of_each().iter().zip(KINDS) {
            let expected = kind.variable.is_none().then_some(kind.description);
            assert_eq!(place.resource().description.as_deref(), expected);
        }
    }

    #[test]
    fn an_address_that_is_no_fact_is_left_to_the_files_of_the_workspace() {
        for uri in [
            "tumult://journal/a.toon",
            "tumult://gameday/a.gameday.toon",
            "tumult://run",
            "tumult://dr-due/x",
            "file:///run/x",
        ] {
            assert_eq!(Place::at(uri), Ok(None), "{uri}");
        }
    }

    #[test]
    fn a_name_that_would_lead_elsewhere_is_refused() {
        let long = format!("tumult://run/{}", "x".repeat(MAX_NAME_CHARS + 1));
        for uri in [
            "tumult://run/",
            "tumult://run/..",
            "tumult://run/%2E%2E",
            "tumult://risk/.",
            "tumult://run/a/b",
            "tumult://run/a%0Ab",
            "tumult://run/%FF",
            long.as_str(),
        ] {
            assert!(Place::at(uri).is_err(), "{uri}");
        }
        let longest = "x".repeat(MAX_NAME_CHARS);
        assert_eq!(checked_name(&longest), Ok(longest.as_str()));
    }

    #[test]
    fn the_lists_hold_every_kind_once() {
        let fixed: Vec<String> = fixed_resources().into_iter().map(|r| r.uri).collect();
        let templates: Vec<String> = templates().into_iter().map(|t| t.uri_template).collect();
        assert_eq!(
            fixed,
            [
                "tumult://fault-catalog",
                "tumult://tool-policy",
                "tumult://dr-due",
                "tumult://gameday-board"
            ]
        );
        assert_eq!(
            templates,
            [
                "tumult://fault-catalog/{plugin}",
                "tumult://risk/{id}",
                "tumult://run/{id}",
                "tumult://draft/{id}",
                "tumult://gameday-scoreboard/{id}",
                "tumult://starmap/{node}"
            ]
        );
    }
}
