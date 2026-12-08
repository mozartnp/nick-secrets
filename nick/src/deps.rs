//! The programs the nick needs from the PATH (NS-52): claude (the agents) and ai-jail with bwrap
//! (the jail). Until the NS-78 envsubst too (the prompts, by bash); the nick binary builds them
//! now (prompt.rs). Checked once, when the nick opens, with
//! the PATH received by parameter (only main.rs reads the environment). A missing one never
//! stops the nick: the status bar says what is missing and what stops working. Without claude no
//! agent opens (app.rs refuses before the launcher). Without the jail the nick does not turn it
//! off: a project with `JAIL_ENABLED="true"` keeps the error of the check of the jail
//! (`jail::check`).
//!
//! The jail is also judged by `launcher::jail_requirements` (NS-75; `bin/nick-agent
//! --jail-requirements` until the NS-81; run once by main.rs):
//! when it says something is missing or out of date, the status bar shows the detected system
//! and each such line with its command (`JailState::Broken`) in the place of the generic phrase,
//! which also catches an ai-jail in the PATH but out of the supported version. When the launcher
//! does not answer as expected (`JailState::Unknown`), the warning is the one of the PATH, as
//! before: it never goes away because of a failure of the launcher.

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Whether `name` is a regular executable file in some directory of `path` (empty entries are
/// skipped; no PATH finds nothing).
pub fn find_in_path(name: &str, path: Option<&OsStr>) -> bool {
    which_in_path(name, path).is_some()
}

/// The first `<dir>/name` of `path` that is a regular executable file, with the rule of
/// `find_in_path` (the jail runs ai-jail by this path, NS-80).
pub fn which_in_path(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join(name))
        .find(|file| is_executable(file))
}

/// A regular file (a link is followed) with some execute bit.
fn is_executable(file: &Path) -> bool {
    std::fs::metadata(file)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

/// Which of the programs the nick needs are in the PATH.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deps {
    pub claude: bool,
    pub ai_jail: bool,
    pub bwrap: bool,
    /// NS-70: codex, optional: without it the step Motor refuses Codex, and the status bar says
    /// nothing (`warning` leaves it out).
    pub codex: bool,
}

impl Default for Deps {
    /// Everything present (the App of the tests).
    fn default() -> Deps {
        Deps {
            claude: true,
            ai_jail: true,
            bwrap: true,
            codex: true,
        }
    }
}

/// What `launcher::jail_requirements` said about the jail of this machine (NS-75).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JailState {
    /// No answer, or not the one of `jail::requirements`: the PATH decides.
    Unknown,
    /// No line `[falta]` nor `[atualizar]`: the jail works here.
    Ok,
    /// The text of the status bar: the detected system and each `[falta]`/`[atualizar]` line
    /// with its command, joined by " · ".
    Broken(String),
}

/// The header of the requirements of the jail (`jail::requirements`, src/jail/, NS-80) and the
/// system after it.
const REQUIREMENTS_HEADER: &str = "Requisitos da jail";
const REQUIREMENTS_SYSTEM: &str = "sistema detectado: ";

impl JailState {
    /// Reads the lines of `--jail-requirements` (`launch::run_jail_requirements`): without them,
    /// or without the header of `jail::requirements` as the first line, `Unknown`.
    pub fn from_requirements(lines: Option<Vec<String>>) -> JailState {
        let Some(lines) = lines else {
            return JailState::Unknown;
        };
        let Some(header) = lines
            .first()
            .filter(|line| line.starts_with(REQUIREMENTS_HEADER))
        else {
            return JailState::Unknown;
        };
        let problems: Vec<&str> = lines
            .iter()
            .map(|line| line.trim())
            .filter(|line| line.starts_with("[falta]") || line.starts_with("[atualizar]"))
            .collect();
        if problems.is_empty() {
            return JailState::Ok;
        }
        let system = header
            .split_once(REQUIREMENTS_SYSTEM)
            .map_or("não identificado", |(_, system)| system.trim());
        JailState::Broken(format!(
            "A jail não funciona nesta máquina (sistema detectado: {system}): {}",
            problems.join(" · ")
        ))
    }
}

impl Deps {
    /// Looks each program up in `path`.
    pub fn check(path: Option<&OsStr>) -> Deps {
        Deps {
            claude: find_in_path("claude", path),
            ai_jail: find_in_path("ai-jail", path),
            bwrap: find_in_path("bwrap", path),
            codex: find_in_path(crate::codex::PROGRAM, path),
        }
    }

    /// The warning of the status bar when something is missing (None when nothing is). With the
    /// jail judged by its requirements (`jail` not `Unknown`), ai-jail and bwrap leave the list
    /// of the PATH: a broken jail shows its requirements instead, ending with " · Veja o
    /// INSTALL.md." (no period right after a command, which would be copied with it).
    pub fn warning(&self, jail: &JailState) -> Option<String> {
        let by_path = *jail == JailState::Unknown;
        let missing: Vec<&str> = [
            (self.claude, "claude"),
            (self.ai_jail || !by_path, "ai-jail"),
            (self.bwrap || !by_path, "bwrap"),
        ]
        .into_iter()
        .filter(|(found, _)| !found)
        .map(|(_, name)| name)
        .collect();
        let broken = match jail {
            JailState::Broken(text) => Some(text),
            _ => None,
        };
        if missing.is_empty() && broken.is_none() {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        if !missing.is_empty() {
            parts.push(format!("Faltam no PATH: {}.", missing.join(", ")));
        }
        if !self.claude {
            parts.push("Sem o claude, o nick não abre agentes.".into());
        }
        if by_path && (!self.ai_jail || !self.bwrap) {
            parts.push(
                "Sem a jail, só abrem agentes os projetos com JAIL_ENABLED=\"false\".".into(),
            );
        }
        match broken {
            Some(text) => parts.push(format!("{text} · Veja o INSTALL.md.")),
            None => parts.push("Veja o INSTALL.md.".into()),
        }
        Some(parts.join(" "))
    }
}

/// Why an agent does not open without claude.
pub const NO_CLAUDE_MESSAGE: &str = "Não dá para abrir agentes: o claude não foi encontrado no \
     PATH. Instale o Claude Code e abra o nick de novo.";

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn exec(dir: &Path, name: &str, mode: u32) -> PathBuf {
        let file = dir.join(name);
        fs::write(&file, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
        file
    }

    #[test]
    fn an_executable_in_a_dir_of_the_path_is_found() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        exec(&b, "claude", 0o755);
        let path = format!("{}:{}", a.display(), b.display());
        assert!(find_in_path("claude", Some(OsStr::new(&path))));
        assert!(!find_in_path("bwrap", Some(OsStr::new(&path))));
        // Only the execute bit of the owner is enough.
        exec(&a, "ai-jail", 0o700);
        assert!(find_in_path("ai-jail", Some(OsStr::new(&path))));
    }

    #[test]
    fn a_file_without_the_execute_bit_or_a_dir_does_not_count() {
        let tmp = tempfile::tempdir().unwrap();
        exec(tmp.path(), "claude", 0o644);
        fs::create_dir_all(tmp.path().join("bwrap")).unwrap();
        let path = tmp.path().display().to_string();
        assert!(!find_in_path("claude", Some(OsStr::new(&path))));
        assert!(!find_in_path("bwrap", Some(OsStr::new(&path))));
    }

    #[test]
    fn a_link_to_an_executable_counts() {
        let tmp = tempfile::tempdir().unwrap();
        let real = exec(tmp.path(), "real", 0o755);
        let bin = tmp.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        std::os::unix::fs::symlink(&real, bin.join("ai-jail")).unwrap();
        let path = bin.display().to_string();
        assert!(find_in_path("ai-jail", Some(OsStr::new(&path))));
    }

    #[test]
    fn no_path_an_empty_one_or_empty_entries_find_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        // An empty entry would be the cwd: a claude there must not count.
        exec(tmp.path(), "claude", 0o755);
        let cwd = std::env::current_dir().unwrap();
        assert!(
            !cwd.join("claude").exists(),
            "no claude in the cwd of the tests"
        );
        assert!(!find_in_path("claude", None));
        assert!(!find_in_path("claude", Some(OsStr::new(""))));
        assert!(!find_in_path("claude", Some(OsStr::new("::"))));
        let path = format!(":{}:", tmp.path().display());
        assert!(find_in_path("claude", Some(OsStr::new(&path))));
    }

    #[test]
    fn check_looks_every_program_up() {
        let tmp = tempfile::tempdir().unwrap();
        exec(tmp.path(), "claude", 0o755);
        exec(tmp.path(), "bwrap", 0o755);
        exec(tmp.path(), "codex", 0o755);
        let path = tmp.path().display().to_string();
        assert_eq!(
            Deps::check(Some(OsStr::new(&path))),
            Deps {
                claude: true,
                ai_jail: false,
                bwrap: true,
                codex: true,
            }
        );
    }

    /// NS-70: codex is looked up (the step Motor refuses Codex without it), but it is optional:
    /// its absence warns nothing, with any state of the jail, and its presence changes no warning.
    #[test]
    fn codex_is_looked_up_but_its_absence_warns_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        for name in ["claude", "ai-jail", "bwrap"] {
            exec(tmp.path(), name, 0o755);
        }
        let path = tmp.path().display().to_string();
        let found = Deps::check(Some(OsStr::new(&path)));
        assert!(!found.codex);
        for jail in [JailState::Unknown, JailState::Ok] {
            assert_eq!(found.warning(&jail), None, "{jail:?}");
        }
        let broken = JailState::Broken("x".into());
        let mut without = deps(false, false, false);
        without.codex = false;
        for jail in [JailState::Unknown, broken] {
            let warning = without.warning(&jail).unwrap();
            assert!(!warning.contains("codex"), "{warning}");
            assert_eq!(Some(warning), deps(false, false, false).warning(&jail));
        }
    }

    fn deps(claude: bool, ai_jail: bool, bwrap: bool) -> Deps {
        Deps {
            claude,
            ai_jail,
            bwrap,
            codex: true,
        }
    }

    /// NS-78: the prompt is built by the nick binary, so envsubst is no longer looked up nor
    /// warned about: a PATH with claude, ai-jail and bwrap, and no envsubst, warns nothing.
    #[test]
    fn only_claude_and_the_jail_are_looked_up() {
        let tmp = tempfile::tempdir().unwrap();
        for name in ["claude", "ai-jail", "bwrap"] {
            exec(tmp.path(), name, 0o755);
        }
        let path = tmp.path().display().to_string();
        let found = Deps::check(Some(OsStr::new(&path)));
        assert_eq!(
            found,
            Deps {
                codex: false,
                ..Deps::default()
            }
        );
        assert_eq!(found.warning(&JailState::Unknown), None);
    }

    /// NS-83: the nick runs no bash (the editor goes by sh), so bash is not looked up either: a
    /// PATH with claude, ai-jail and bwrap, and neither bash nor envsubst (a new dir with only the
    /// three), warns nothing.
    #[test]
    fn bash_is_not_a_dependency_of_the_nick() {
        let tmp = tempfile::tempdir().unwrap();
        for name in ["claude", "ai-jail", "bwrap"] {
            exec(tmp.path(), name, 0o755);
        }
        let path = tmp.path().display().to_string();
        let path = Some(OsStr::new(&path));
        assert!(
            !find_in_path("bash", path),
            "bash is not in the PATH of the case"
        );
        let found = Deps::check(path);
        assert_eq!(
            found,
            Deps {
                codex: false,
                ..Deps::default()
            }
        );
        for jail in [JailState::Unknown, JailState::Ok] {
            assert_eq!(found.warning(&jail), None, "{jail:?}");
        }
    }

    #[test]
    fn nothing_missing_means_no_warning() {
        for jail in [JailState::Unknown, JailState::Ok] {
            assert_eq!(Deps::default().warning(&jail), None, "{jail:?}");
            assert_eq!(deps(true, true, true).warning(&jail), None, "{jail:?}");
        }
    }

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_string).collect()
    }

    const ARCH_OK: &str = "Requisitos da jail (JAIL_ENABLED=\"true\") — sistema detectado: Linux (Arch)\n  \
         [ok]    ai-jail 3.5.0\n  [ok]    bwrap (bubblewrap)\nVersão suportada do ai-jail: 3.2.0 ou mais \
         nova da série 3.x.\nO nick não instala nada: rode os comandos acima você mesmo.\n";
    const ARCH_BROKEN: &str = "Requisitos da jail (JAIL_ENABLED=\"true\") — sistema detectado: Linux \
         (Arch)\n  [atualizar] ai-jail 2.14.0  →  yay -S ai-jail-bin\n  [falta] bwrap (bubblewrap)  \
         →  sudo pacman -S bubblewrap\nVersão suportada do ai-jail: 3.2.0 ou mais nova da série \
         3.x.\nO nick não instala nada: rode os comandos acima você mesmo.\n";

    #[test]
    fn the_state_of_the_jail_comes_from_the_requirement_lines() {
        assert_eq!(JailState::from_requirements(None), JailState::Unknown);
        assert_eq!(
            JailState::from_requirements(Some(lines(ARCH_OK))),
            JailState::Ok
        );
        assert_eq!(
            JailState::from_requirements(Some(lines(ARCH_BROKEN))),
            JailState::Broken(
                "A jail não funciona nesta máquina (sistema detectado: Linux (Arch)): \
                 [atualizar] ai-jail 2.14.0  →  yay -S ai-jail-bin · [falta] bwrap (bubblewrap)  →  \
                 sudo pacman -S bubblewrap"
                    .into()
            )
        );
        // Only ai-jail missing.
        let missing = "Requisitos da jail (JAIL_ENABLED=\"true\") — sistema detectado: Linux (Debian/Ubuntu)\n  \
             [falta] ai-jail  →  cargo install --locked ai-jail\n  [ok]    bwrap (bubblewrap)\n";
        assert_eq!(
            JailState::from_requirements(Some(lines(missing))),
            JailState::Broken(
                "A jail não funciona nesta máquina (sistema detectado: Linux (Debian/Ubuntu)): \
                 [falta] ai-jail  →  cargo install --locked ai-jail"
                    .into()
            )
        );
        // An output that is not the one of jail::requirements is not trusted: the text of
        // the PATH stays.
        for text in ["", "\n", "qualquer coisa\n", "  [falta] ai-jail  →  x\n"] {
            assert_eq!(
                JailState::from_requirements(Some(lines(text))),
                JailState::Unknown,
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_broken_jail_shows_the_requirements_in_the_place_of_the_generic_phrase() {
        let broken = JailState::from_requirements(Some(lines(ARCH_BROKEN)));
        let expected_jail = "A jail não funciona nesta máquina (sistema detectado: Linux (Arch)): \
             [atualizar] ai-jail 2.14.0  →  yay -S ai-jail-bin · [falta] bwrap (bubblewrap)  →  \
             sudo pacman -S bubblewrap · Veja o INSTALL.md.";
        // bwrap out of the PATH: no "Faltam no PATH" for the jail, the requirements instead.
        assert_eq!(
            deps(true, true, false).warning(&broken).as_deref(),
            Some(expected_jail)
        );
        // ai-jail in the PATH but out of the supported version (no warning before NS-75).
        assert_eq!(
            deps(true, true, true).warning(&broken).as_deref(),
            Some(expected_jail)
        );
        // claude keeps its phrase, first; the INSTALL.md stays at the end.
        assert_eq!(
            deps(false, false, false).warning(&broken).as_deref(),
            Some(
                format!(
                    "Faltam no PATH: claude. Sem o claude, o nick não abre agentes. {expected_jail}"
                )
                .as_str()
            )
        );
    }

    #[test]
    fn a_working_jail_leaves_only_claude() {
        assert_eq!(
            deps(false, true, true).warning(&JailState::Ok).as_deref(),
            Some(
                "Faltam no PATH: claude. Sem o claude, o nick não abre agentes. \
                 Veja o INSTALL.md."
            )
        );
    }

    #[test]
    fn without_the_requirements_the_jail_warning_is_the_one_of_the_path() {
        // The launcher did not run (or said something unexpected): the warning never goes away.
        assert_eq!(
            deps(true, false, false)
                .warning(&JailState::Unknown)
                .as_deref(),
            Some(
                "Faltam no PATH: ai-jail, bwrap. Sem a jail, só abrem agentes os projetos com \
                 JAIL_ENABLED=\"false\". Veja o INSTALL.md."
            )
        );
    }

    #[test]
    fn the_warning_lists_what_is_missing_and_what_stops_working() {
        assert_eq!(
            deps(false, true, true)
                .warning(&JailState::Unknown)
                .as_deref(),
            Some(
                "Faltam no PATH: claude. Sem o claude, o nick não abre agentes. \
                 Veja o INSTALL.md."
            )
        );
        assert_eq!(
            deps(true, false, true)
                .warning(&JailState::Unknown)
                .as_deref(),
            Some(
                "Faltam no PATH: ai-jail. Sem a jail, só abrem agentes os projetos com \
                 JAIL_ENABLED=\"false\". Veja o INSTALL.md."
            )
        );
        assert_eq!(
            deps(true, false, false)
                .warning(&JailState::Unknown)
                .as_deref(),
            Some(
                "Faltam no PATH: ai-jail, bwrap. Sem a jail, só abrem agentes os projetos com \
                 JAIL_ENABLED=\"false\". Veja o INSTALL.md."
            )
        );
        assert_eq!(
            deps(false, false, false)
                .warning(&JailState::Unknown)
                .as_deref(),
            Some(
                "Faltam no PATH: claude, ai-jail, bwrap. Sem o claude, o nick não abre agentes. \
                 Sem a jail, só abrem agentes os projetos com JAIL_ENABLED=\"false\". Veja o \
                 INSTALL.md."
            )
        );
    }

    #[test]
    fn the_refusal_without_claude_is_literal() {
        assert_eq!(
            NO_CLAUDE_MESSAGE,
            "Não dá para abrir agentes: o claude não foi encontrado no PATH. Instale o Claude \
             Code e abra o nick de novo."
        );
    }
}
