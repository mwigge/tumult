//! The register of information (RoI) of DORA Art. 28(3), in the form the
//! EBA collects it: ITS (EU) 2024/2956 and the EBA data point model 4.0.
//!
//! [`codes`] holds the closed lists of template `B_06.01` (functions) and
//! the types of ICT service of `B_02.02`, with the `eba_` codes a register
//! file carries. [`check`] keeps the function register of `org.yaml`
//! within them, so it holds only values an authority takes. [`b0601`]
//! writes the register as the table file of `B_06.01`. [`import`] reads
//! the register an entity files, as a report package or its table files,
//! for the lake. [`reconcile`] sets the register in force against the
//! external peers the functions reach.

pub mod b0601;
pub mod check;
pub mod codes;
pub mod import;
mod package;
pub mod reconcile;
mod tables;
