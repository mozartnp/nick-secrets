//! NS-105: the controlled repetition (ABOUT.md, "Repetição controlada (NS-105)"). For PO, Tech
//! Leader and Review, a case (`case.rs`) is run with the default and some variants of the NS-91,
//! several times each, without interaction, from the same state of the project and the same
//! answers, each run in a shallow temporary git repository out of the project (`git.rs`), with
//! its consumption measured by the readers of the NS-90 and limits of quota (`quota.rs`).

pub mod case;
pub mod git;
