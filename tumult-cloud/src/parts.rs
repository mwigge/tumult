//! The forms of the ids a step gives a cloud call, and the one function
//! that builds the path of every call from them.
//!
//! A value of a step goes into the URL, the query or the body of a call
//! only after it is checked against the form its provider gives that id.
//! Each form is as wide as its provider allows, less every character that
//! has a meaning in a URL: no form takes `/`, `\`, `?`, `#`, `%`, `;`, `@`,
//! `&`, white space, a control character or a part of only dots, so a value
//! can not change which call is sent: one entry of `cloud` stands for the
//! calls of its own function only.

use tumult_plugin::native::{NativeArgs, NativeArgument};

use crate::error::CloudError;

/// The kind of an id a cloud call takes from a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdKind {
    /// An AWS region, such as `eu-north-1`: it names the host of a call.
    AwsRegion,
    /// An FIS experiment template id, such as `EXT1a2b3c`: 1 to 64 letters,
    /// digits, `-` and `_`.
    FisTemplate,
    /// An FIS experiment id, such as `EXP1a2b3c`.
    FisExperiment,
    /// An EC2 instance id: `i-` and 8 or 17 hexadecimal digits.
    Ec2Instance,
    /// An Azure subscription id: a UUID.
    AzureSubscription,
    /// An Azure resource group name. Azure: 1 to 90 characters, each a
    /// letter or a digit (`Char.IsLetterOrDigit`, so in any script), `_`,
    /// `-`, `.`, `(` or `)`, not ending in `.` (Azure resource name rules,
    /// `Microsoft.Resources/resourcegroups`). Tumult takes only a letter or
    /// a digit that is its own NFKC form.
    AzureResourceGroup,
    /// An Azure Chaos Studio experiment name. Azure: at least 1 character,
    /// none of `< > % & : ? # / \` (the `name` pattern of
    /// `Microsoft.Chaos/experiments`). Tumult takes of those only letters
    /// and digits that are their own NFKC form and the other ASCII
    /// punctuation but `;` and `@`, no name of only dots, and keeps it to
    /// 260 characters.
    AzureExperiment,
    /// A GCP project id. Google: 6 to 30 lower case letters, digits and
    /// `-`, from a letter, not ending in `-` (Resource Manager, creating
    /// projects). A domain-scoped project of an older account is that id
    /// after its domain and one `:`, such as `example.com:my-project`; the
    /// `:` is only there.
    GcpProject,
    /// A GCP zone. Google gives a zone, as every Compute Engine resource, a
    /// name of 1 to 63 characters matching `[a-z]([-a-z0-9]*[a-z0-9])?`
    /// (Compute Engine, naming resources), such as `us-central1-a`.
    GcpZone,
    /// A GCP instance name: 1 to 63 lower case letters, digits and `-`,
    /// starting with a letter and not ending in `-`.
    GcpInstance,
}

impl IdKind {
    /// Whether `value` is an id of this kind.
    #[must_use]
    pub fn takes(self, value: &str) -> bool {
        match self {
            Self::AwsRegion => aws_region(value),
            Self::FisTemplate | Self::FisExperiment => fis_id(value),
            Self::Ec2Instance => value.strip_prefix("i-").is_some_and(|hex| {
                matches!(hex.len(), 8 | 17)
                    && hex
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            }),
            Self::AzureSubscription => uuid(value),
            Self::AzureResourceGroup => {
                (1..=90).contains(&value.chars().count())
                    && !value.ends_with('.')
                    && its_own_nfkc_form(value)
                    && value
                        .chars()
                        .all(|c| letter_or_digit(c) || matches!(c, '-' | '_' | '.' | '(' | ')'))
            }
            Self::AzureExperiment => azure_experiment(value),
            Self::GcpProject => match value.split_once(':') {
                Some((domain, id)) => domain_name(domain) && gcp_project_id(id),
                None => gcp_project_id(value),
            },
            // Both are Compute Engine names.
            Self::GcpZone | Self::GcpInstance => (1..=63).contains(&value.len()) && gcp_name(value),
        }
    }

    /// The form of this kind, in words.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            Self::AwsRegion => "an AWS region, such as eu-north-1",
            Self::FisTemplate => "an FIS template id: 1 to 64 letters, digits, - and _",
            Self::FisExperiment => "an FIS experiment id: 1 to 64 letters, digits, - and _",
            Self::Ec2Instance => "an EC2 instance id: i- and 8 or 17 hexadecimal digits",
            Self::AzureSubscription => "an Azure subscription id, a UUID",
            Self::AzureResourceGroup => {
                "an Azure resource group: 1 to 90 letters, digits, -, _, ., ( and ), not \
                 ending in ."
            }
            Self::AzureExperiment => {
                "an Azure Chaos Studio experiment name: 1 to 260 characters, none of < > % & : \
                 ? # / \\ ; @, white space or a control character, not only dots"
            }
            Self::GcpProject => {
                "a GCP project id: 6 to 30 lower case letters, digits and -, from a letter, \
                 after a domain and : for a domain-scoped project"
            }
            Self::GcpZone => {
                "a GCP zone: 1 to 63 lower case letters, digits and -, from a letter, such as \
                 us-central1-a"
            }
            Self::GcpInstance => {
                "a GCP instance name: 1 to 63 lower case letters, digits and -, from a letter"
            }
        }
    }
}

/// `<area>-<place>-<digits>`, with an optional middle part, all lower case:
/// `us-east-1`, `us-gov-west-1`, `ap-southeast-2`.
fn aws_region(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    let Some((number, words)) = parts.split_last() else {
        return false;
    };
    (3..=4).contains(&parts.len())
        && value.len() <= 32
        && !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
        && words
            .iter()
            .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase()))
}

/// 1 to 64 letters, digits, `-` and `_`: the ids FIS gives.
fn fis_id(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// A UUID in its 8-4-4-4-12 hexadecimal form.
fn uuid(value: &str) -> bool {
    let parts: Vec<&str> = value.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(part, len)| part.len() == len && part.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Lower case letters, digits and `-`, from a letter, not ending in `-`.
fn gcp_name(value: &str) -> bool {
    value.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && !value.ends_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A project id: 6 to 30 characters of [`gcp_name`].
fn gcp_project_id(value: &str) -> bool {
    (6..=30).contains(&value.len()) && gcp_name(value)
}

/// A domain name of two labels or more, in lower case: each label 1 to 63
/// letters, digits and `-`, not starting or ending in `-`.
fn domain_name(value: &str) -> bool {
    let labels: Vec<&str> = value.split('.').collect();
    value.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// The name of a Chaos Studio experiment, as [`IdKind::AzureExperiment`]
/// says.
fn azure_experiment(value: &str) -> bool {
    (1..=260).contains(&value.chars().count())
        && !value.chars().all(|c| c == '.')
        && its_own_nfkc_form(value)
        && value.chars().all(|c| {
            letter_or_digit(c)
                || c.is_ascii_punctuation()
                    && !matches!(
                        c,
                        '<' | '>' | '%' | '&' | ':' | '?' | '#' | '/' | '\\' | ';' | '@'
                    )
        })
}

/// A letter (a Unicode category of L) or a decimal digit (Nd) that is its
/// own NFKC form: no full-width or circled form, no ligature, and no
/// format, mark or space character, so a name reads as it shows.
fn letter_or_digit(c: char) -> bool {
    use unicode_general_category::{get_general_category, GeneralCategory as Category};
    matches!(
        get_general_category(c),
        Category::UppercaseLetter
            | Category::LowercaseLetter
            | Category::TitlecaseLetter
            | Category::ModifierLetter
            | Category::OtherLetter
            | Category::DecimalNumber
    ) && its_own_nfkc_form(c.encode_utf8(&mut [0; 4]))
}

/// Whether `value` is its own NFKC form.
fn its_own_nfkc_form(value: &str) -> bool {
    use unicode_normalization::UnicodeNormalization;
    value.nfkc().eq(value.chars())
}

/// The arguments of each function of `tumult-cloud` that become a part of
/// its call, with the kind of id each one is.
const ARGUMENTS: &[(&str, &[(&str, IdKind)])] = &[
    (
        "aws_fis_start_experiment",
        &[
            ("experiment_template_id", IdKind::FisTemplate),
            ("region", IdKind::AwsRegion),
        ],
    ),
    (
        "aws_fis_stop_experiment",
        &[
            ("experiment_id", IdKind::FisExperiment),
            ("experiment_template_id", IdKind::FisTemplate),
            ("region", IdKind::AwsRegion),
        ],
    ),
    (
        "aws_fis_experiment_status",
        &[
            ("experiment_id", IdKind::FisExperiment),
            ("experiment_template_id", IdKind::FisTemplate),
            ("region", IdKind::AwsRegion),
        ],
    ),
    (
        "aws_ec2_stop_instance",
        &[
            ("instance_id", IdKind::Ec2Instance),
            ("region", IdKind::AwsRegion),
        ],
    ),
    (
        "aws_ec2_terminate_instance",
        &[
            ("instance_id", IdKind::Ec2Instance),
            ("region", IdKind::AwsRegion),
        ],
    ),
    ("azure_chaos_start", AZURE),
    ("azure_chaos_cancel", AZURE),
    ("azure_chaos_status", AZURE),
    (
        "gcp_compute_stop_instance",
        &[
            ("project", IdKind::GcpProject),
            ("zone", IdKind::GcpZone),
            ("instance", IdKind::GcpInstance),
        ],
    ),
];

/// The arguments of the Azure Chaos Studio functions.
const AZURE: &[(&str, IdKind)] = &[
    ("subscription", IdKind::AzureSubscription),
    ("resource_group", IdKind::AzureResourceGroup),
    ("experiment_id", IdKind::AzureExperiment),
];

/// One declared argument.
const fn argument(name: &'static str, required: bool, meaning: &'static str) -> NativeArgument {
    NativeArgument {
        name,
        kind: "text",
        required,
        meaning,
    }
}

const AWS_REGION: NativeArgument = argument(
    "region",
    false,
    "the AWS region, such as eu-north-1; else AWS_REGION or AWS_DEFAULT_REGION",
);
const FIS_SUBJECT: [NativeArgument; 3] = [
    argument(
        "experiment_id",
        false,
        "the FIS experiment; or give experiment_template_id",
    ),
    argument(
        "experiment_template_id",
        false,
        "the FIS template, for its experiments",
    ),
    AWS_REGION,
];
const EC2: [NativeArgument; 2] = [
    argument("instance_id", true, "the EC2 instance, such as i-0123abcd"),
    AWS_REGION,
];
const AZURE_DECLARED: [NativeArgument; 3] = [
    argument("subscription", true, "the Azure subscription id"),
    argument(
        "resource_group",
        true,
        "the resource group of the experiment",
    ),
    argument(
        "experiment_id",
        true,
        "the name of the Chaos Studio experiment",
    ),
];

/// The arguments each function declares, as the executor reads them. The
/// names are those of [`ARGUMENTS`].
const DECLARED: &[(&str, &[NativeArgument])] = &[
    (
        "aws_fis_start_experiment",
        &[
            argument("experiment_template_id", true, "the FIS template to start"),
            AWS_REGION,
        ],
    ),
    ("aws_fis_stop_experiment", &FIS_SUBJECT),
    ("aws_fis_experiment_status", &FIS_SUBJECT),
    ("aws_ec2_stop_instance", &EC2),
    ("aws_ec2_terminate_instance", &EC2),
    ("azure_chaos_start", &AZURE_DECLARED),
    ("azure_chaos_cancel", &AZURE_DECLARED),
    ("azure_chaos_status", &AZURE_DECLARED),
    (
        "gcp_compute_stop_instance",
        &[
            argument("project", true, "the GCP project id"),
            argument("zone", true, "the zone, such as europe-north1-a"),
            argument("instance", true, "the name of the instance"),
        ],
    ),
];

/// The arguments `function` declares.
#[must_use]
pub fn declared(function: &str) -> &'static [NativeArgument] {
    DECLARED
        .iter()
        .find(|(name, _)| *name == function)
        .map_or(&[], |(_, arguments)| arguments)
}

/// The arguments of `function` that become a part of its call, with their
/// kind.
#[must_use]
pub fn arguments_of(function: &str) -> &'static [(&'static str, IdKind)] {
    ARGUMENTS
        .iter()
        .find(|(name, _)| *name == function)
        .map_or(&[], |(_, arguments)| arguments)
}

/// The first argument of a step of `function` with `args` whose value is
/// not an id of its kind, or `None`. An argument left out is the concern
/// of the function; a value that is not text is never an id.
#[must_use]
pub fn refused_argument(function: &str, args: &NativeArgs) -> Option<&'static str> {
    arguments_of(function)
        .iter()
        .find(|(name, kind)| match args.get(*name) {
            None | Some(serde_json::Value::Null) => false,
            Some(serde_json::Value::String(text)) => !kind.takes(text),
            Some(_) => true,
        })
        .map(|(name, _)| *name)
}

/// `value`, when it is an id of `kind`.
///
/// # Errors
///
/// [`CloudError::InvalidConfig`] naming `field` and the form, without the
/// value, when it is not.
pub fn checked<'a>(
    field: &'static str,
    kind: IdKind,
    value: &'a str,
) -> Result<&'a str, CloudError> {
    if kind.takes(value) {
        return Ok(value);
    }
    Err(CloudError::InvalidConfig {
        field,
        reason: format!("is not {}", kind.describe()),
    })
}

/// One part of the path of a call.
pub(crate) enum Part<'a> {
    /// A part the function names itself.
    Fixed(&'static str),
    /// A part a step gives, with the name of its argument and its kind.
    Given(&'static str, IdKind, &'a str),
}

/// The path of a call, `/` and its parts: each given part is checked first.
///
/// # Errors
///
/// [`CloudError::InvalidConfig`] for the first given part that is not an
/// id of its kind.
pub(crate) fn path(parts: &[Part<'_>]) -> Result<String, CloudError> {
    let mut path = String::new();
    for part in parts {
        path.push('/');
        match part {
            Part::Fixed(text) => path.push_str(text),
            Part::Given(field, kind, value) => path.push_str(checked(field, *kind, value)?),
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_takes_the_form_of_its_provider_and_no_text_that_changes_a_url() {
        let fits: &[(IdKind, &[&str])] = &[
            (
                IdKind::AwsRegion,
                &["us-east-1", "us-gov-west-1", "ap-southeast-2"],
            ),
            (IdKind::FisTemplate, &["EXTabc123EXAMPLE", "EXT1"]),
            (IdKind::FisExperiment, &["EXP9", "EXPabc123"]),
            (IdKind::Ec2Instance, &["i-0123abcd", "i-0123456789abcdef0"]),
            (
                IdKind::AzureSubscription,
                &["00000000-0000-0000-0000-000000000000"],
            ),
            (
                IdKind::AzureResourceGroup,
                &["rg-chaos", "exp_vm.shutdown(1)", "rg-göteborg", "Résumé_1"],
            ),
            (
                IdKind::AzureExperiment,
                &["exp-1", "Shut-down-VMs(v2)", "exp=1,2+3!", "exp.ü"],
            ),
            (
                IdKind::GcpProject,
                &[
                    "tumult-lab",
                    "proj-123456",
                    "example.com:tumult-lab",
                    "a-b.example.org:proj-1",
                ],
            ),
            (
                IdKind::GcpZone,
                &[
                    "us-central1-a",
                    "europe-west4-b",
                    "us-central1-ai1a",
                    "me-central2-c",
                ],
            ),
            (IdKind::GcpInstance, &["vm-1", "a"]),
        ];
        for (kind, values) in fits {
            for value in *values {
                assert!(kind.takes(value), "{kind:?} {value}");
            }
            for value in [
                "", ".", "..", "...", "a/b", "a?b", "a#b", "a%2F", "a&b", "a b", "a\\b", "a;b",
                "a@b", "a\tb", "a\nb", "a\u{7f}b", "a\u{85}b", "a\u{a0}b",
            ] {
                assert!(!kind.takes(value), "{kind:?} {value:?}");
            }
        }
        assert!(!IdKind::AzureResourceGroup.takes(&"a".repeat(91)));
        assert!(IdKind::AzureResourceGroup.takes(&"ö".repeat(90)));
        assert!(!IdKind::AzureResourceGroup.takes("rg."));
        assert!(!IdKind::AzureResourceGroup.takes("rg,1"));
        assert!(!IdKind::AzureExperiment.takes("exp:1"));
        assert!(!IdKind::AzureExperiment.takes("exp<1>"));
        assert!(!IdKind::GcpProject.takes("Tumult-lab"));
        assert!(!IdKind::GcpProject.takes("lab"));
        for value in [
            "example.com:lab",
            "example:tumult-lab",
            ":tumult-lab",
            "example.com:",
            "example..com:tumult-lab",
            "a:b.com:tumult-lab",
            "example.com:tumult-lab:x",
            "Example.com:tumult-lab",
            "-a.com:tumult-lab",
        ] {
            assert!(!IdKind::GcpProject.takes(value), "{value}");
        }
        assert!(!IdKind::GcpInstance.takes("vm-"));
        assert!(!IdKind::Ec2Instance.takes("i-0123ABCD"));
        assert!(!IdKind::FisExperiment.takes(&"E".repeat(65)));
        assert!(!IdKind::AwsRegion.takes("us-east-1.evil.test"));
    }

    #[test]
    fn a_uuid_and_a_zone_are_refused_in_any_part_out_of_their_form() {
        for value in [
            "00000000-0000-0000-0000-00000000000",
            "00000000-0000-0000-0000-0000000000000",
            "0000000g-0000-0000-0000-000000000000",
            "00000000-0000-0000-0000",
            "00000000-0000-0000-0000-000000000000-0000",
            "000000000-000-0000-0000-000000000000",
        ] {
            assert!(!IdKind::AzureSubscription.takes(value), "{value}");
        }
        for value in [
            "-central1-a",
            "US-central1-a",
            "us-central1-",
            "1us-central1-a",
            "us_central1-a",
        ] {
            assert!(!IdKind::GcpZone.takes(value), "{value}");
        }
        assert!(!IdKind::GcpZone.takes(&format!("a{}", "b".repeat(63))));
    }

    #[test]
    fn each_kind_says_its_form_in_words() {
        assert_eq!(
            IdKind::GcpZone.describe(),
            "a GCP zone: 1 to 63 lower case letters, digits and -, from a letter, such as \
             us-central1-a"
        );
        let kinds = [
            IdKind::AwsRegion,
            IdKind::FisTemplate,
            IdKind::FisExperiment,
            IdKind::Ec2Instance,
            IdKind::AzureSubscription,
            IdKind::AzureResourceGroup,
            IdKind::AzureExperiment,
            IdKind::GcpProject,
            IdKind::GcpZone,
            IdKind::GcpInstance,
        ];
        let texts: std::collections::BTreeSet<&str> = kinds.iter().map(|k| k.describe()).collect();
        assert_eq!(texts.len(), kinds.len());
        assert!(texts.iter().all(|text| text.len() > 10));
    }

    #[test]
    fn a_refused_argument_is_named_and_a_left_out_one_is_not() {
        let args: NativeArgs = [
            (
                "subscription".to_string(),
                serde_json::json!("00000000-0000-0000-0000-000000000000"),
            ),
            ("resource_group".to_string(), serde_json::json!("rg/../x")),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            refused_argument("azure_chaos_cancel", &args),
            Some("resource_group")
        );
        let number: NativeArgs = [("instance_id".to_string(), serde_json::json!(5))]
            .into_iter()
            .collect();
        assert_eq!(
            refused_argument("aws_ec2_stop_instance", &number),
            Some("instance_id")
        );
        assert_eq!(
            refused_argument("aws_ec2_stop_instance", &NativeArgs::new()),
            None
        );
    }

    #[test]
    fn every_function_names_the_arguments_of_its_call() {
        for function in crate::native::FUNCTIONS {
            assert!(!arguments_of(function).is_empty(), "{function}");
        }
    }

    #[test]
    fn each_function_declares_its_own_arguments_and_no_other_name_declares_any() {
        let names = |function: &str| -> Vec<&str> {
            declared(function)
                .iter()
                .map(|argument| argument.name)
                .collect()
        };
        assert_eq!(
            names("aws_fis_start_experiment"),
            ["experiment_template_id", "region"]
        );
        for function in crate::native::FUNCTIONS {
            let declared = names(function);
            for (part, _) in arguments_of(function) {
                assert!(declared.contains(part), "{function} {part}");
            }
        }
        assert!(declared("aws_fis_start").is_empty());
    }

    /// The characters a URL reads as more than text, which no part takes,
    /// after NFKC too.
    const SEPARATORS: &str = "/\\?#%;@&";

    /// Characters that look like letters, digits or separators and are not
    /// their own NFKC form, or are format, mark or space characters.
    const LOOK_ALIKES: [char; 16] = [
        '\u{ff0f}', // full-width solidus
        '\u{ff21}', // full-width A
        '\u{ff11}', // full-width 1
        '\u{2460}', // circled 1
        '\u{2488}', // digit 1 full stop
        '\u{200b}', // zero-width space
        '\u{200f}', // right-to-left mark
        '\u{202e}', // right-to-left override
        '\u{feff}', // byte order mark
        '\u{0301}', // combining acute accent
        '\u{fe56}', // small question mark
        '\u{ff03}', // full-width number sign
        '\u{fb01}', // ligature fi
        '\u{2024}', // one dot leader
        '\u{00a0}', // no-break space
        '\u{2215}', // division slash
    ];

    #[test]
    fn no_name_takes_a_character_that_is_not_its_own_nfkc_form() {
        for kind in [IdKind::AzureResourceGroup, IdKind::AzureExperiment] {
            for c in LOOK_ALIKES {
                for value in [format!("rg{c}1"), format!("{c}rg"), format!("rg{c}")] {
                    assert!(!kind.takes(&value), "{kind:?} {value:?}");
                }
            }
            for value in ["rg-göteborg", "Résumé_1", "東京", "проба"] {
                assert!(kind.takes(value), "{kind:?} {value}");
            }
        }
        // `e` and a combining accent: the NFC and NFKC form is one letter.
        assert!(!IdKind::AzureResourceGroup.takes("re\u{301}sume"));
    }

    #[test]
    fn every_name_a_kind_takes_is_its_own_nfkc_form_without_a_separator() {
        use unicode_normalization::UnicodeNormalization;
        let pool: Vec<char> = "aZ09-_.()!$'*+,=[]^`{|}~ é東ß"
            .chars()
            .chain(SEPARATORS.chars())
            .chain(LOOK_ALIKES)
            .collect();
        let mut state: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            usize::try_from(state % bound as u64).expect("a small number")
        };
        let kinds = [
            IdKind::AwsRegion,
            IdKind::FisTemplate,
            IdKind::FisExperiment,
            IdKind::Ec2Instance,
            IdKind::AzureSubscription,
            IdKind::AzureResourceGroup,
            IdKind::AzureExperiment,
            IdKind::GcpProject,
            IdKind::GcpZone,
            IdKind::GcpInstance,
        ];
        let mut taken = 0;
        for _ in 0..20_000 {
            let length = 1 + next(8);
            let value: String = (0..length).map(|_| pool[next(pool.len())]).collect();
            for kind in kinds {
                if !kind.takes(&value) {
                    continue;
                }
                taken += 1;
                let normal: String = value.nfkc().collect();
                assert_eq!(normal, value, "{kind:?} took {value:?}");
                assert!(
                    !normal.chars().any(|c| SEPARATORS.contains(c)),
                    "{kind:?} took {value:?}"
                );
            }
        }
        assert!(taken > 1_000, "only {taken} values were taken");
    }

    #[test]
    fn a_refusal_names_the_field_and_the_form_but_not_the_value() {
        let error = checked("zone", IdKind::GcpZone, "secret-value/x").unwrap_err();
        let text = error.to_string();
        assert!(text.contains("zone"), "{text}");
        assert!(!text.contains("secret-value"), "{text}");
    }
}
