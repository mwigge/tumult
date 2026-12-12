//! The closed lists of the register of information, with the codes the
//! EBA takes. They hold for data point model 4.0, which the EBA keeps for
//! the 2027 collection.
//!
//! Sources: the EBA "List of possible values for all data fields with drop
//! downs" (3 March 2025) and "ITS on RoI, Annex 2 list of licensed
//! activities" (updated to DPM 4.0). The tests pin the size of each list
//! and some of its codes against those files.

/// A member of an EBA closed list: the code a register file carries and
/// its EBA label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Member {
    pub code: &'static str,
    pub label: &'static str,
}

/// The types of entity that Annex II of the ITS lists a licensed activity
/// for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holders {
    /// Every type of entity: the supporting function.
    All,
    /// These types of entity only, as `eba_CT` codes.
    Only(&'static [&'static str]),
}

/// A licensed activity, the closed list of `B_06.01` column `c0020`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Activity {
    pub code: &'static str,
    pub label: &'static str,
    pub holders: Holders,
}

impl Activity {
    /// Whether Annex II lists the activity for the type of entity
    /// `entity_type`, an `eba_CT` code.
    #[must_use]
    pub fn is_listed_for(&self, entity_type: &str) -> bool {
        match self.holders {
            Holders::All => true,
            Holders::Only(types) => types.contains(&entity_type),
        }
    }
}

/// Short names `org.yaml` takes for two activities, next to the codes.
pub const ACTIVITY_NAMES: [(&str, &str); 2] = [
    ("payment-services", "eba_TA:x28"),
    ("supporting-function", "eba_TA:x276"),
];

/// The licensed activity `value` names: the `eba_TA` code of one of
/// [`ACTIVITIES`], or a short name of [`ACTIVITY_NAMES`].
#[must_use]
pub fn activity(value: &str) -> Option<&'static Activity> {
    let code = ACTIVITY_NAMES
        .iter()
        .find(|(name, _)| *name == value)
        .map_or(value, |(_, code)| code);
    ACTIVITIES.iter().find(|a| a.code == code)
}

/// The type of entity `value` names: the `eba_CT` code of one of
/// [`ENTITY_TYPES`], or its label in any case.
#[must_use]
pub fn entity_type(value: &str) -> Option<&'static Member> {
    let value = value.trim();
    ENTITY_TYPES
        .iter()
        .find(|t| t.code == value || t.label.eq_ignore_ascii_case(value))
}

/// The criticality or importance assessment of a function, the closed
/// list of `B_06.01` column `c0050`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Criticality {
    /// The function is critical or important.
    CriticalOrImportant,
    /// The function is neither critical nor important.
    NotCriticalOrImportant,
    /// The assessment was not performed.
    NotAssessed,
}

impl Criticality {
    /// Every member, in the order of the EBA list.
    pub const ALL: [Self; 3] = [
        Self::CriticalOrImportant,
        Self::NotCriticalOrImportant,
        Self::NotAssessed,
    ];

    /// The code a register file carries.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::CriticalOrImportant => "eba_BT:x28",
            Self::NotCriticalOrImportant => "eba_BT:x29",
            Self::NotAssessed => "eba_BT:x21",
        }
    }

    /// The EBA label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::CriticalOrImportant => "Yes",
            Self::NotCriticalOrImportant => "No",
            Self::NotAssessed => "Assessment not performed",
        }
    }
}

/// The impact of discontinuing a function, the closed list of `B_06.01`
/// column `c0100`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Impact {
    Low,
    Medium,
    High,
    /// The assessment was not performed.
    NotAssessed,
}

impl Impact {
    /// Every member, in the order of the EBA list.
    pub const ALL: [Self; 4] = [Self::Low, Self::Medium, Self::High, Self::NotAssessed];

    /// The word `org.yaml` takes for the member.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::NotAssessed => "not_assessed",
        }
    }

    /// The member `org.yaml` names with `word`.
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|impact| impact.word() == word)
    }

    /// The code a register file carries.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Low => "eba_ZZ:x791",
            Self::Medium => "eba_ZZ:x792",
            Self::High => "eba_ZZ:x793",
            Self::NotAssessed => "eba_ZZ:x799",
        }
    }

    /// The EBA label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::NotAssessed => "Assessment not performed",
        }
    }
}

/// A column of a template: its DPM code, as a register file names it, and
/// its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Column {
    pub code: &'static str,
    pub name: &'static str,
}

/// The columns of `B_06.01` in the DPM numbering. The Official Journal
/// numbers them differently from `0050` on; the ESAs take the DPM numbers
/// (RoI FAQ 46).
#[rustfmt::skip]
pub const B0601_COLUMNS: &[Column] = &[
    Column { code: "c0010", name: "Function identifier" },
    Column { code: "c0020", name: "Licenced activity" },
    Column { code: "c0030", name: "Function name" },
    Column { code: "c0040", name: "LEI of the financial entity" },
    Column { code: "c0050", name: "Criticality or importance assessment" },
    Column { code: "c0060", name: "Reasons for criticality or importance" },
    Column { code: "c0070", name: "Date of the last assessment of criticality or importance" },
    Column { code: "c0080", name: "Recovery time objective of the function" },
    Column { code: "c0090", name: "Recovery point objective of the function" },
    Column { code: "c0100", name: "Impact of discontinuing the function" },
];

/// The licensed activities of Annex II, by code, with the types of entity
/// it lists each one for.
#[rustfmt::skip]
pub const ACTIVITIES: &[Activity] = &[
    Activity { code: "eba_TA:x28", label: "Payment services", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x104", label: "Foreign exchange services", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x133", label: "Reception and transmission of orders", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x307", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x134", label: "Execution of orders on behalf of clients", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x136", label: "Portfolio management", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x137", label: "Investment advice", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x307", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x138", label: "Underwriting of financial instruments and/or placing of financial instruments on a firm commitment basis", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x139", label: "Placing of financial instruments without a firm commitment basis", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x140", label: "Operation of an MTF", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x305", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x141", label: "Operation of an OTF", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x305", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x143", label: "Granting credits or loans to investors", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x144", label: "Advice to undertakings on capital structure, industrial strategy and related matters and advice and services relating to mergers and the purchase of undertakings", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x146", label: "Investment research and financial analysis", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x147", label: "Services related to underwriting", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x162", label: "Taking deposits and other repayable funds", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x163", label: "Lending activities", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x164", label: "Financial leasing", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x165", label: "Issuing and administering other means of payment", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x166", label: "Guarantees and commitments", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x167", label: "Guarantees and commitments related to securities lending and borrowing, within the meaning of point 6 of Annex I to Directive 2013/36/EU", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x168", label: "Trading for own account or for account of customers", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x169", label: "Participation in securities issues and the provision of services relating to such issues", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x170", label: "Advisory services", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x171", label: "Money broking", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x172", label: "Portfolio management and advice", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x173", label: "Dealing on own account", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x174", label: "Safekeeping and administration of securities", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x175", label: "Safekeeping and administration of financial instruments for the account of clients", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x176", label: "safe-keeping and administration in relation to shares or units of collective investment undertakings", holders: Holders::Only(&["eba_CT:x307"]) },
    Activity { code: "eba_TA:x177", label: "non-core services (safekeeping and administration in relation to units of collective investment undertakings)", holders: Holders::Only(&["eba_CT:x639"]) },
    Activity { code: "eba_TA:x178", label: "Safe custody services", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x179", label: "Credit reference services", holders: Holders::Only(&["eba_CT:x12"]) },
    Activity { code: "eba_TA:x180", label: "Issuing electronic money", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x302"]) },
    Activity { code: "eba_TA:x181", label: "reception and transmission of orders for crypto-assets on behalf of clients", holders: Holders::Only(&["eba_CT:x303"]) },
    Activity { code: "eba_TA:x182", label: "Portfolio management on crypto-assets", holders: Holders::Only(&["eba_CT:x303"]) },
    Activity { code: "eba_TA:x183", label: "management of portfolios of investments (AIFMD)", holders: Holders::Only(&["eba_CT:x307"]) },
    Activity { code: "eba_TA:x184", label: "management of portfolios of investments (UCITSD)", holders: Holders::Only(&["eba_CT:x639"]) },
    Activity { code: "eba_TA:x185", label: "Non-Life Insurance: Classes 1 and 2: ‘Accident and Health Insurance’", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x186", label: "Non-Life Insurance: Classes 1 (fourth indent), 3, 7 and 10: ‘Motor Insurance’", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x187", label: "Non-Life Insurance: Classes 1 (fourth indent), 4, 6, 7 and 12: ‘Marine and Transport Insurance’", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x188", label: "Non-Life Insurance: Classes 1 (fourth indent), 5, 7 and 11: ‘Aviation Insurance’", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x189", label: "Non-Life Insurance: Classes 8 and 9: ‘Insurance against Fire and other Damage to Property’", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x190", label: "Non-Life Insurance: Classes 10, 11, 12 and 13: ‘Liability Insurance’", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x191", label: "Non-Life Insurance: Classes 14 and 15: ‘Credit and Suretyship Insurance’", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x192", label: "Non-Life Insurance: All classes, at the choice of the Member States, which shall notify the other Member States and the Commission of their choice", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x193", label: "Life Insurance: The life insurance referred to in points (a)(i), (ii) and (iii) of Article 2(3) excluding those referred to in II and III", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x194", label: "Life Insurance: Marriage assurance, birth assurance", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x195", label: "Life Insurance: The insurance referred to in points (a)(i) and (ii) of Article 2(3), which are linked to investment funds", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x196", label: "Life Insurance: Permanent health insurance, referred to in point (a)(iv) of Article 2(3)", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x197", label: "Life Insurance: Tontines, referred to in point (b)(i) of Article 2(3)", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x198", label: "Life Insurance: Capital redemption operations, referred to in point (b)(ii) of Article 2(3)", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x199", label: "Life Insurance: Management of group pension funds, referred to in point (b)(iii) and (iv) of Article 2(3)", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x200", label: "Life Insurance: The operations referred to in point (b)(v) of Article 2(3)", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x201", label: "Life Insurance: The operations referred to in Article 2(3)(c)", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:x202", label: "insurance distribution", holders: Holders::Only(&["eba_CT:x320"]) },
    Activity { code: "eba_TA:x203", label: "reinsurance distribution", holders: Holders::Only(&["eba_CT:x320"]) },
    Activity { code: "eba_TA:x204", label: "Investment services related to the underlying of the derivatives", holders: Holders::Only(&["eba_CT:x12", "eba_CT:x599"]) },
    Activity { code: "eba_TA:x205", label: "Retirement-benefit related operations and activities arising therefrom", holders: Holders::Only(&["eba_CT:x311"]) },
    Activity { code: "eba_TA:x206", label: "issuance of credit ratings", holders: Holders::Only(&["eba_CT:x312"]) },
    Activity { code: "eba_TA:x207", label: "administering the arrangements for determining a benchmark", holders: Holders::Only(&["eba_CT:x313"]) },
    Activity { code: "eba_TA:x208", label: "collecting, analysing or processing input data for the purpose of determining a benchmark", holders: Holders::Only(&["eba_CT:x313"]) },
    Activity { code: "eba_TA:x209", label: "determining a benchmark through the application of a formula or other method of calculation or by an assessment of input data provided for that purpose", holders: Holders::Only(&["eba_CT:x313"]) },
    Activity { code: "eba_TA:x210", label: "publication of benchmark", holders: Holders::Only(&["eba_CT:x313"]) },
    Activity { code: "eba_TA:x211", label: "Provision of crowdfunding services", holders: Holders::Only(&["eba_CT:x314"]) },
    Activity { code: "eba_TA:x212", label: "ancillary non-securitisation services", holders: Holders::Only(&["eba_CT:x315"]) },
    Activity { code: "eba_TA:x213", label: "ancillary securitisation services", holders: Holders::Only(&["eba_CT:x315"]) },
    Activity { code: "eba_TA:x214", label: "collection and maintenance of the records of derivatives (non-SFTs)", holders: Holders::Only(&["eba_CT:x306"]) },
    Activity { code: "eba_TA:x215", label: "collection and maintenance of the records of SFTs", holders: Holders::Only(&["eba_CT:x306"]) },
    Activity { code: "eba_TA:x216", label: "collection and maintenance of the records of securitisations", holders: Holders::Only(&["eba_CT:x315"]) },
    Activity { code: "eba_TA:x217", label: "activity as approved publication arrangement", holders: Holders::Only(&["eba_CT:x308"]) },
    Activity { code: "eba_TA:x218", label: "activity as consolidated tape provider", holders: Holders::Only(&["eba_CT:x308"]) },
    Activity { code: "eba_TA:x219", label: "activity as approved reporting mechanism", holders: Holders::Only(&["eba_CT:x308"]) },
    Activity { code: "eba_TA:x220", label: "Services enabling cash to be placed on a payment account as well as all the operations required for operating a payment account", holders: Holders::Only(&["eba_CT:x300", "eba_CT:x302"]) },
    Activity { code: "eba_TA:x221", label: "Services enabling cash withdrawals from a payment account as well as all the operations required for operating a payment account", holders: Holders::Only(&["eba_CT:x300", "eba_CT:x302"]) },
    Activity { code: "eba_TA:x222", label: "Execution of payment transactions, including transfers of funds on a payment account with the user’s payment service provider or with another payment service provider", holders: Holders::Only(&["eba_CT:x300", "eba_CT:x302"]) },
    Activity { code: "eba_TA:x223", label: "Execution of payment transactions where the funds are covered by a credit line for a payment service user", holders: Holders::Only(&["eba_CT:x300", "eba_CT:x302"]) },
    Activity { code: "eba_TA:x224", label: "Issuing of payment instruments and/or acquiring of payment transactions", holders: Holders::Only(&["eba_CT:x300", "eba_CT:x302"]) },
    Activity { code: "eba_TA:x225", label: "Money remittance", holders: Holders::Only(&["eba_CT:x300", "eba_CT:x302"]) },
    Activity { code: "eba_TA:x226", label: "Payment initiation services", holders: Holders::Only(&["eba_CT:x300", "eba_CT:x302"]) },
    Activity { code: "eba_TA:x227", label: "Account information services", holders: Holders::Only(&["eba_CT:x300", "eba_CT:x301", "eba_CT:x302"]) },
    Activity { code: "eba_TA:x228", label: "Providing custody and administration of crypto-assets on behalf of clients", holders: Holders::Only(&["eba_CT:x303"]) },
    Activity { code: "eba_TA:x229", label: "operation of a trading platform for crypto-assets", holders: Holders::Only(&["eba_CT:x303"]) },
    Activity { code: "eba_TA:x230", label: "Operation of a Regulated Market", holders: Holders::Only(&["eba_CT:x305"]) },
    Activity { code: "eba_TA:x231", label: "exchange of crypto-assets for funds", holders: Holders::Only(&["eba_CT:x303"]) },
    Activity { code: "eba_TA:x232", label: "exchange of crypto-assets for other crypto-assets", holders: Holders::Only(&["eba_CT:x303"]) },
    Activity { code: "eba_TA:x233", label: "execution of orders for crypto-assets on behalf of clients", holders: Holders::Only(&["eba_CT:x303"]) },
    Activity { code: "eba_TA:x234", label: "placing of crypto-assets", holders: Holders::Only(&["eba_CT:x303"]) },
    Activity { code: "eba_TA:x235", label: "providing advice on crypto-assets", holders: Holders::Only(&["eba_CT:x303"]) },
    Activity { code: "eba_TA:x236", label: "providing transfer services for crypto-assets on behalf of clients", holders: Holders::Only(&["eba_CT:x303"]) },
    Activity { code: "eba_TA:x237", label: "issuance of asset-referenced tokens", holders: Holders::Only(&["eba_CT:x310"]) },
    Activity { code: "eba_TA:x238", label: "notary service", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x239", label: "central maintenance service", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x240", label: "settlement service", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x241", label: "Organising a securities lending mechanism, as agent among participants of a securities settlement system", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x242", label: "collateral management services", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x243", label: "general collateral management services", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x244", label: "Establishing CSD links, providing, maintaining or operating securities accounts in relation to the settlement service, collateral management, other ancillary services", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x245", label: "Settlement matching, instruction routing, trade confirmation, trade verification", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x246", label: "Services related to shareholders’ registers", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x247", label: "Supporting the processing of corporate actions, including tax, general meetings and information services", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x248", label: "New issue services, including allocation and management of ISIN codes and similar codes", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x249", label: "Instruction routing and processing, fee collection and processing and related reporting", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x250", label: "Providing regulatory reporting", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x251", label: "Providing information, data and statistics to market/census bureaus or other governmental or inter-governmental entities", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x252", label: "Providing IT services", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x253", label: "Providing cash accounts to, and accepting deposits from, participants in a securities settlement system and holders of securities accounts, within the meaning of point 1 of Annex I to Directive 2013/36/EU", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x254", label: "Providing cash credit for reimbursement no later than the following business day, cash lending to pre-finance corporate actions and lending securities to holders of securities accounts, within the meaning of point 2 of Annex I to Directive 2013/36/EU", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x255", label: "Payment services involving processing of cash and foreign exchange transactions, within the meaning of point 4 of Annex I to Directive 2013/36/EU", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x256", label: "Treasury activities involving foreign exchange and transferable securities related to managing participants’ long balances", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x257", label: "Any other NCA-permitted non-banking-type ancillary services not specified in Annex of Regulation (EU) No 909/2014 (CSDR) - Section B", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x258", label: "Any other NCA-permitted Banking-type ancillary services not specified in Annex of Regulation (EU) No 909/2014 (CSDR) - Section C", holders: Holders::Only(&["eba_CT:x304"]) },
    Activity { code: "eba_TA:x259", label: "interposition between counterparties", holders: Holders::Only(&["eba_CT:x643"]) },
    Activity { code: "eba_TA:x260", label: "risk management", holders: Holders::Only(&["eba_CT:x307"]) },
    Activity { code: "eba_TA:x261", label: "legal and fund management accounting services", holders: Holders::Only(&["eba_CT:x307", "eba_CT:x639"]) },
    Activity { code: "eba_TA:x262", label: "customer inquiries", holders: Holders::Only(&["eba_CT:x307", "eba_CT:x639"]) },
    Activity { code: "eba_TA:x263", label: "valuation and pricing, including tax returns", holders: Holders::Only(&["eba_CT:x307", "eba_CT:x639"]) },
    Activity { code: "eba_TA:x264", label: "regulatory compliance monitoring", holders: Holders::Only(&["eba_CT:x307", "eba_CT:x639"]) },
    Activity { code: "eba_TA:x265", label: "maintenance of unit-/shareholder register", holders: Holders::Only(&["eba_CT:x307"]) },
    Activity { code: "eba_TA:x266", label: "unit/shares issues and redemptions", holders: Holders::Only(&["eba_CT:x307"]) },
    Activity { code: "eba_TA:x267", label: "maintenance of unit-holder register", holders: Holders::Only(&["eba_CT:x639"]) },
    Activity { code: "eba_TA:x268", label: "unit issues and redemptions", holders: Holders::Only(&["eba_CT:x639"]) },
    Activity { code: "eba_TA:x269", label: "contract settlements (including certificate dispatch)", holders: Holders::Only(&["eba_CT:x307", "eba_CT:x639"]) },
    Activity { code: "eba_TA:x270", label: "distribution of income", holders: Holders::Only(&["eba_CT:x307", "eba_CT:x639"]) },
    Activity { code: "eba_TA:x271", label: "record keeping", holders: Holders::Only(&["eba_CT:x307", "eba_CT:x639"]) },
    Activity { code: "eba_TA:x272", label: "Marketing", holders: Holders::Only(&["eba_CT:x307", "eba_CT:x639"]) },
    Activity { code: "eba_TA:x273", label: "services necessary to meet the fiduciary duties of the AIFM", holders: Holders::Only(&["eba_CT:x307"]) },
    Activity { code: "eba_TA:x274", label: "investment advice concerning one or more of the instruments listed in Annex I, Section C to Directive 2004/39/EC", holders: Holders::Only(&["eba_CT:x639"]) },
    Activity { code: "eba_TA:x275", label: "Ancillary services", holders: Holders::Only(&["eba_CT:x314"]) },
    Activity { code: "eba_TA:x276", label: "supporting function", holders: Holders::All },
    Activity { code: "eba_TA:qx277", label: "Non-life reinsurance activities", holders: Holders::Only(&["eba_CT:x309"]) },
    Activity { code: "eba_TA:qx278", label: "Life-reinsurance activities", holders: Holders::Only(&["eba_CT:x309"]) },
];

/// The types of entity, the closed list of `B_01.02` column `c0040`.
#[rustfmt::skip]
pub const ENTITY_TYPES: &[Member] = &[
    Member { code: "eba_CT:x12", label: "Credit institutions" },
    Member { code: "eba_CT:x300", label: "payment institution" },
    Member { code: "eba_CT:x301", label: "account information service providers" },
    Member { code: "eba_CT:x302", label: "electronic money institutions" },
    Member { code: "eba_CT:x303", label: "crypto-asset service providers" },
    Member { code: "eba_CT:x304", label: "central security depository" },
    Member { code: "eba_CT:x305", label: "trading venues" },
    Member { code: "eba_CT:x306", label: "trade repositories" },
    Member { code: "eba_CT:x307", label: "managers of alternative investment funds" },
    Member { code: "eba_CT:x308", label: "data reporting service providers" },
    Member { code: "eba_CT:x309", label: "insurance and reinsurance undertakings" },
    Member { code: "eba_CT:x310", label: "issuers of asset-referenced tokens" },
    Member { code: "eba_CT:x311", label: "institutions for occupational retirement provision" },
    Member { code: "eba_CT:x312", label: "credit rating agency" },
    Member { code: "eba_CT:x313", label: "administrator of critical benchmarks" },
    Member { code: "eba_CT:x314", label: "crowdfunding service providers" },
    Member { code: "eba_CT:x315", label: "securitisation repository" },
    Member { code: "eba_CT:x316", label: "other financial entity" },
    Member { code: "eba_CT:x317", label: "Non-financial entity: ICT intra-group service provider" },
    Member { code: "eba_CT:x318", label: "Non-financial entity: Other than ICT intra-group service provider" },
    Member { code: "eba_CT:x320", label: "insurance intermediaries, reinsurance intermediaries and ancillary insurance intermediaries" },
    Member { code: "eba_CT:x599", label: "Investment firms" },
    Member { code: "eba_CT:x639", label: "Asset management companies" },
    Member { code: "eba_CT:x643", label: "Central counterparties (CCPs)" },
];

/// The types of ICT service, the closed list of `B_02.02` column `c0060`
/// (Annex III of the ITS).
#[rustfmt::skip]
pub const SERVICE_TYPES: &[Member] = &[
    Member { code: "eba_TA:S01", label: "ICT project management" },
    Member { code: "eba_TA:S02", label: "ICT Development" },
    Member { code: "eba_TA:S03", label: "ICT help desk and first level support" },
    Member { code: "eba_TA:S04", label: "ICT security management services" },
    Member { code: "eba_TA:S05", label: "Provision of data" },
    Member { code: "eba_TA:S06", label: "Data analysis" },
    Member { code: "eba_TA:S07", label: "ICT, facilities and hosting services (excluding Cloud services)" },
    Member { code: "eba_TA:S08", label: "Computation" },
    Member { code: "eba_TA:S09", label: "Non-Cloud Data storage" },
    Member { code: "eba_TA:S10", label: "Telecom carrier" },
    Member { code: "eba_TA:S11", label: "Network infrastructure" },
    Member { code: "eba_TA:S12", label: "Hardware and physical devices" },
    Member { code: "eba_TA:S13", label: "Software licencing (excluding SaaS)" },
    Member { code: "eba_TA:S14", label: "ICT operation management (including maintenance)" },
    Member { code: "eba_TA:S15", label: "ICT Consulting" },
    Member { code: "eba_TA:S16", label: "ICT Risk management" },
    Member { code: "eba_TA:S17", label: "Cloud services: IaaS" },
    Member { code: "eba_TA:S18", label: "Cloud services: PaaS" },
    Member { code: "eba_TA:S19", label: "Cloud services: SaaS" },
];

/// The types of identification code of an ICT third-party service
/// provider, the closed list of `B_05.01` columns `c0020`, `c0040` and
/// `c0120`, and of the columns that give the type of a provider code in
/// `B_02.02` and `B_07.01`.
#[rustfmt::skip]
pub const CODE_TYPES: &[Member] = &[
    Member { code: "eba_qCO:qx2000", label: "LEI" },
    Member { code: "eba_qCO:qx2001", label: "National identity number" },
    Member { code: "eba_qCO:qx2002", label: "EUID" },
    Member { code: "eba_qCO:qx2003", label: "Company registration number" },
    Member { code: "eba_qCO:qx2004", label: "VAT number" },
    Member { code: "eba_qCO:qx2005", label: "Passport number" },
];

/// The types of code that name a person: a national identity number and
/// a passport number.
const PERSONAL_CODE_TYPES: [&str; 2] = ["eba_qCO:qx2001", "eba_qCO:qx2005"];

/// Whether a code of the type `code_type` names a person.
#[must_use]
pub fn is_personal_code_type(code_type: &str) -> bool {
    PERSONAL_CODE_TYPES.contains(&code_type)
}

/// A provider that is a legal person, in `B_05.01` column `c0070`.
pub const LEGAL_PERSON: &str = "eba_CT:x212";
/// A provider that is an individual, in `B_05.01` column `c0070`.
pub const INDIVIDUAL: &str = "eba_CT:x213";

/// The types of person of a provider, the closed list of `B_05.01`
/// column `c0070`.
pub const PERSON_TYPES: &[Member] = &[
    Member {
        code: LEGAL_PERSON,
        label: "Legal person",
    },
    Member {
        code: INDIVIDUAL,
        label: "Individual",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(members: impl IntoIterator<Item = &'static str>) -> Vec<&'static str> {
        let mut codes: Vec<&str> = members.into_iter().collect();
        codes.sort_unstable();
        codes.dedup();
        codes
    }

    /// The EBA list of values and Annex II both hold 131 distinct codes.
    #[test]
    fn the_activity_list_holds_the_131_codes_of_the_eba_list_each_once() {
        assert_eq!(ACTIVITIES.len(), 131);
        assert_eq!(codes(ACTIVITIES.iter().map(|a| a.code)).len(), 131);
        assert!(ACTIVITIES.iter().all(|a| a.code.starts_with("eba_TA:")));
    }

    #[test]
    fn spot_activities_carry_their_eba_code_and_label() {
        let spots = [
            ("eba_TA:x28", "Payment services"),
            ("eba_TA:x104", "Foreign exchange services"),
            ("eba_TA:x180", "Issuing electronic money"),
            ("eba_TA:x276", "supporting function"),
            ("eba_TA:x227", "Account information services"),
            ("eba_TA:qx277", "Non-life reinsurance activities"),
            ("eba_TA:qx278", "Life-reinsurance activities"),
        ];
        for (code, label) in spots {
            let found = ACTIVITIES.iter().find(|a| a.code == code);
            assert_eq!(found.map(|a| a.label), Some(label), "{code}");
        }
        let x192 = ACTIVITIES.iter().find(|a| a.code == "eba_TA:x192").unwrap();
        assert!(x192.label.starts_with("Non-Life Insurance: All classes"));
    }

    /// Annex II lists payment services for credit institutions only: a
    /// payment institution has its own eight payment activities.
    #[test]
    fn annex_ii_lists_an_activity_for_its_types_of_entity_only() {
        let payment = activity("eba_TA:x28").unwrap();
        assert!(payment.is_listed_for("eba_CT:x12"));
        assert!(!payment.is_listed_for("eba_CT:x300"));
        let information = activity("eba_TA:x227").unwrap();
        for holder in ["eba_CT:x300", "eba_CT:x301", "eba_CT:x302"] {
            assert!(information.is_listed_for(holder), "{holder}");
        }
        assert!(!information.is_listed_for("eba_CT:x12"));
        let support = activity("supporting-function").unwrap();
        assert!(ENTITY_TYPES.iter().all(|t| support.is_listed_for(t.code)));
        assert_eq!(support.holders, Holders::All);
        let listed: Vec<&str> = ACTIVITIES
            .iter()
            .flat_map(|a| match a.holders {
                Holders::All => &[][..],
                Holders::Only(types) => types,
            })
            .copied()
            .collect();
        assert!(
            listed.iter().all(|t| entity_type(t).is_some()),
            "{listed:?}"
        );
        assert_eq!(
            ACTIVITIES
                .iter()
                .filter(|a| a.holders == Holders::All)
                .count(),
            1
        );
    }

    #[test]
    fn an_activity_is_named_by_its_code_or_a_short_name() {
        assert_eq!(activity("payment-services").unwrap().code, "eba_TA:x28");
        assert_eq!(activity("eba_TA:x28").unwrap().code, "eba_TA:x28");
        assert_eq!(activity("eba_TA:x180").unwrap().code, "eba_TA:x180");
        assert_eq!(activity("supporting-function").unwrap().code, "eba_TA:x276");
        for unknown in ["e-money", "Payment services", "x28", "eba_TA:x29", ""] {
            assert_eq!(activity(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn an_entity_type_is_named_by_its_code_or_its_label_in_any_case() {
        assert_eq!(ENTITY_TYPES.len(), 24);
        assert_eq!(codes(ENTITY_TYPES.iter().map(|t| t.code)).len(), 24);
        let firm = entity_type("eba_CT:x599").unwrap();
        assert_eq!(firm.label, "Investment firms");
        assert_eq!(entity_type("investment firms"), Some(firm));
        assert_eq!(entity_type(" Investment Firms "), Some(firm));
        assert_eq!(
            entity_type("Credit institutions").unwrap().code,
            "eba_CT:x12"
        );
        assert_eq!(entity_type("investment firm"), None);
        assert_eq!(entity_type("eba_CT:x999"), None);
    }

    #[test]
    fn the_service_types_are_s01_to_s19() {
        let expected: Vec<String> = (1..=19).map(|n| format!("eba_TA:S{n:02}")).collect();
        let found: Vec<&str> = SERVICE_TYPES.iter().map(|s| s.code).collect();
        assert_eq!(found, expected);
        let label = |code: &str| SERVICE_TYPES.iter().find(|s| s.code == code).unwrap().label;
        assert_eq!(label("eba_TA:S01"), "ICT project management");
        assert_eq!(label("eba_TA:S17"), "Cloud services: IaaS");
        assert_eq!(label("eba_TA:S19"), "Cloud services: SaaS");
    }

    #[test]
    fn criticality_carries_the_eba_yes_no_and_not_performed_codes() {
        let members: Vec<(&str, &str)> = Criticality::ALL
            .iter()
            .map(|c| (c.code(), c.label()))
            .collect();
        assert_eq!(
            members,
            [
                ("eba_BT:x28", "Yes"),
                ("eba_BT:x29", "No"),
                ("eba_BT:x21", "Assessment not performed"),
            ]
        );
    }

    #[test]
    fn impact_is_a_word_in_org_yaml_and_an_eba_code_in_the_file() {
        let members: Vec<(&str, &str, &str)> = Impact::ALL
            .iter()
            .map(|i| (i.word(), i.code(), i.label()))
            .collect();
        assert_eq!(
            members,
            [
                ("low", "eba_ZZ:x791", "Low"),
                ("medium", "eba_ZZ:x792", "Medium"),
                ("high", "eba_ZZ:x793", "High"),
                ("not_assessed", "eba_ZZ:x799", "Assessment not performed"),
            ]
        );
        for impact in Impact::ALL {
            assert_eq!(Impact::from_word(impact.word()), Some(impact));
        }
        for unknown in ["High", "eba_ZZ:x793", "severe", ""] {
            assert_eq!(Impact::from_word(unknown), None, "{unknown}");
        }
    }

    /// The DPM numbers run from `c0010` to `c0100` with no gap, so the
    /// impact is `c0100`, not the `0110` of the Official Journal.
    #[test]
    fn b_06_01_columns_are_numbered_c0010_to_c0100_with_no_gap() {
        let found: Vec<&str> = B0601_COLUMNS.iter().map(|c| c.code).collect();
        let expected: Vec<String> = (1..=10).map(|n| format!("c{:04}", n * 10)).collect();
        assert_eq!(found, expected);
        let name = |code: &str| B0601_COLUMNS.iter().find(|c| c.code == code).unwrap().name;
        assert_eq!(name("c0010"), "Function identifier");
        assert_eq!(name("c0020"), "Licenced activity");
        assert_eq!(name("c0050"), "Criticality or importance assessment");
        assert_eq!(name("c0100"), "Impact of discontinuing the function");
    }

    /// A passport number and a national identity number name a person.
    /// The other types of code name a business in a public register.
    #[test]
    fn the_types_of_code_say_which_name_a_person() {
        let found: Vec<(&str, bool)> = CODE_TYPES
            .iter()
            .map(|t| (t.code, is_personal_code_type(t.code)))
            .collect();
        assert_eq!(
            found,
            [
                ("eba_qCO:qx2000", false),
                ("eba_qCO:qx2001", true),
                ("eba_qCO:qx2002", false),
                ("eba_qCO:qx2003", false),
                ("eba_qCO:qx2004", false),
                ("eba_qCO:qx2005", true),
            ]
        );
        assert!(!is_personal_code_type("eba_qCO:qx2006"));
        assert!(!is_personal_code_type(""));
        let label = |code: &str| CODE_TYPES.iter().find(|t| t.code == code).unwrap().label;
        assert_eq!(label("eba_qCO:qx2000"), "LEI");
        assert_eq!(label("eba_qCO:qx2005"), "Passport number");
    }

    #[test]
    fn a_provider_is_a_legal_person_or_an_individual() {
        let found: Vec<&str> = PERSON_TYPES.iter().map(|t| t.code).collect();
        assert_eq!(found, ["eba_CT:x212", "eba_CT:x213"]);
        assert_eq!(LEGAL_PERSON, "eba_CT:x212");
        assert_eq!(INDIVIDUAL, "eba_CT:x213");
    }
}
