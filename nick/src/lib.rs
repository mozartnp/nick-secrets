//! The nick shell: the `nick` program, a TUI that lists the nick modules, the projects of
//! each module and the tickets of each project, kept in an SQLite database in the user's state
//! directory, and opens the agent of a ticket in an embedded terminal through its launcher
//! (launcher/, NS-81: the old bin/nick-agent) (ABOUT.md, "Rust no projeto: a casca `nick`
//! (NS-31)", "Rust no projeto: tickets na casca `nick` (NS-32)" and "Rust no projeto: agentes na
//! casca `nick` (NS-33)"). Since the NS-38 the
//! navigation is a tree (tree.rs, "Rust no projeto: navegação em árvore (NS-38)"). The modules are
//! public so the integration tests in tests/ can use them; the binary (main.rs) only wires them
//! together.
pub mod agent_session;
pub mod agents;
pub mod app;
pub mod bindings;
pub mod claude;
pub mod codex;
pub mod complexity;
pub mod config;
pub mod db;
pub mod deps;
pub mod docs;
pub mod editor;
pub mod engines;
pub mod epics;
pub(crate) mod exec;
pub mod instructions;
pub mod jail;
pub mod keys;
pub mod launch;
pub mod launcher;
pub mod marquee;
pub mod mascot;
pub mod modules;
pub mod paths;
pub mod projects;
pub mod prompt;
pub mod quality;
pub mod repetition;
pub mod snapshot;
pub mod stages;
pub mod suggestion;
pub mod terminal;
pub mod tickets;
pub mod tree;
pub mod ui;
pub mod usage;
pub mod variants;
pub mod version;
