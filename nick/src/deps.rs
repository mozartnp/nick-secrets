//! Agent engines and jail programs are detected once at startup (NS-87).
//! Missing jail programs never disable the project jail.
//!
//! The jail is also judged by `launcher::jail_requirements` (NS-75; `bin/nick-agent
//! --jail-requirements` until the NS-81; run once by main.rs):
//! when it says something is missing or out of date, the status bar shows the detected system
//! and each such line with its command (`JailState::Broken`) in the place of the generic phrase,
//! which also catches an ai-jail in the PATH but out of the supported version. When the launcher
//! does not answer as expected (`JailState::Unknown`), the warning is the one of the PATH, as
//! before: it never goes away because of a failure of the launcher.

use crate::agents::Engine;
use crate::engines::EngineSettings;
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
    pub fn has(&self, engine: Engine) -> bool {
        match engine {
            Engine::Claude => self.claude,
            Engine::Codex => self.codex,
        }
    }

    /// Looks each program up in `path`.
    pub fn check(path: Option<&OsStr>) -> Deps {
        Deps {
            claude: find_in_path("claude", path),
            ai_jail: find_in_path("ai-jail", path),
            bwrap: find_in_path("bwrap", path),
            codex: find_in_path(crate::codex::PROGRAM, path),
        }
    }

    pub fn engine_warning(&self, settings: &EngineSettings) -> Option<String> {
        if !self.claude && !self.codex {
            return Some("Nenhum motor de agente no PATH: instale o Claude ou o Codex (ver docs/motores.md).".into());
        }
        settings
            .active(self)
            .into_iter()
            .find(|&e| !self.has(e))
            .map(|e| {
                format!(
                    "O {} está ativo nas Configurações, mas o {} não está no PATH.",
                    e.label(),
                    e.key()
                )
            })
    }

    /// The warning of the status bar when something is missing (None when nothing is). With the
    /// jail judged by its requirements (`jail` not `Unknown`), ai-jail and bwrap leave the list
    /// of the PATH: a broken jail shows its requirements instead, ending with " · Veja o
    /// README.md." (no period right after a command, which would be copied with it).
    pub fn warning(&self, jail: &JailState, settings: &EngineSettings) -> Option<String> {
        let by_path = *jail == JailState::Unknown;
        let missing: Vec<&str> = [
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
            return self.engine_warning(settings);
        }
        let mut parts: Vec<String> = self.engine_warning(settings).into_iter().collect();
        if !missing.is_empty() {
            parts.push(format!("Faltam no PATH: {}.", missing.join(", ")));
        }
        if by_path && (!self.ai_jail || !self.bwrap) {
            parts.push(
                "Sem a jail, só abrem agentes os projetos com JAIL_ENABLED=\"false\".".into(),
            );
        }
        match broken {
            Some(text) => parts.push(format!("{text} · Veja o README.md.")),
            None => parts.push("Veja o README.md.".into()),
        }
        Some(parts.join(" "))
    }
}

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
            assert_eq!(
                found.warning(&jail, &EngineSettings::default()),
                None,
                "{jail:?}"
            );
        }
    }

    #[test]
    fn engine_warnings_with_each_jail_state() {
        for jail in [
            JailState::Unknown,
            JailState::Ok,
            JailState::Broken("jail".into()),
        ] {
            for (claude, codex, choice, message) in [
                (
                    false,
                    false,
                    None,
                    "Nenhum motor de agente no PATH: instale o Claude ou o Codex (ver docs/motores.md).",
                ),
                (
                    false,
                    false,
                    Some("codex"),
                    "Nenhum motor de agente no PATH: instale o Claude ou o Codex (ver docs/motores.md).",
                ),
                (
                    true,
                    false,
                    Some("claude,codex"),
                    "O Codex está ativo nas Configurações, mas o codex não está no PATH.",
                ),
                (
                    false,
                    true,
                    Some("claude"),
                    "O Claude está ativo nas Configurações, mas o claude não está no PATH.",
                ),
                (false, true, None, ""),
                (true, false, Some("claude"), ""),
            ] {
                let deps = Deps {
                    claude,
                    codex,
                    ..Deps::default()
                };
                let settings = EngineSettings {
                    chosen: choice.and_then(crate::engines::parse),
                    preferred: None,
                };
                let suffix = if matches!(jail, JailState::Broken(_)) {
                    "jail · Veja o README.md."
                } else {
                    ""
                };
                let expected = format!("{message} {suffix}").trim().to_string();
                assert_eq!(
                    deps.warning(&jail, &settings),
                    (!expected.is_empty()).then_some(expected)
                );
            }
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
        assert_eq!(
            found.warning(&JailState::Unknown, &EngineSettings::default()),
            None
        );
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
            assert_eq!(
                found.warning(&jail, &EngineSettings::default()),
                None,
                "{jail:?}"
            );
        }
    }

    #[test]
    fn nothing_missing_means_no_warning() {
        for jail in [JailState::Unknown, JailState::Ok] {
            assert_eq!(
                Deps::default().warning(&jail, &EngineSettings::default()),
                None,
                "{jail:?}"
            );
            assert_eq!(
                deps(true, true, true).warning(&jail, &EngineSettings::default()),
                None,
                "{jail:?}"
            );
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
             sudo pacman -S bubblewrap · Veja o README.md.";
        // bwrap out of the PATH: no "Faltam no PATH" for the jail, the requirements instead.
        assert_eq!(
            deps(true, true, false)
                .warning(&broken, &EngineSettings::default())
                .as_deref(),
            Some(expected_jail)
        );
        // ai-jail in the PATH but out of the supported version (no warning before NS-75).
        assert_eq!(
            deps(true, true, true)
                .warning(&broken, &EngineSettings::default())
                .as_deref(),
            Some(expected_jail)
        );
        assert_eq!(
            deps(false, false, false)
                .warning(&broken, &EngineSettings::default())
                .as_deref(),
            Some(expected_jail)
        );
    }

    #[test]
    fn a_working_jail_and_codex_need_no_warning() {
        assert_eq!(
            deps(false, true, true)
                .warning(&JailState::Ok, &EngineSettings::default())
                .as_deref(),
            None
        );
    }

    #[test]
    fn without_the_requirements_the_jail_warning_is_the_one_of_the_path() {
        // The launcher did not run (or said something unexpected): the warning never goes away.
        assert_eq!(
            deps(true, false, false)
                .warning(&JailState::Unknown, &EngineSettings::default())
                .as_deref(),
            Some(
                "Faltam no PATH: ai-jail, bwrap. Sem a jail, só abrem agentes os projetos com \
                 JAIL_ENABLED=\"false\". Veja o README.md."
            )
        );
    }

    #[test]
    fn the_warning_lists_what_is_missing_and_what_stops_working() {
        assert_eq!(
            deps(false, true, true)
                .warning(&JailState::Unknown, &EngineSettings::default())
                .as_deref(),
            None
        );
        assert_eq!(
            deps(true, false, true)
                .warning(&JailState::Unknown, &EngineSettings::default())
                .as_deref(),
            Some(
                "Faltam no PATH: ai-jail. Sem a jail, só abrem agentes os projetos com \
                 JAIL_ENABLED=\"false\". Veja o README.md."
            )
        );
        assert_eq!(
            deps(true, false, false)
                .warning(&JailState::Unknown, &EngineSettings::default())
                .as_deref(),
            Some(
                "Faltam no PATH: ai-jail, bwrap. Sem a jail, só abrem agentes os projetos com \
                 JAIL_ENABLED=\"false\". Veja o README.md."
            )
        );
        assert_eq!(
            deps(false, false, false)
                .warning(&JailState::Unknown, &EngineSettings::default())
                .as_deref(),
            Some(
                "Faltam no PATH: ai-jail, bwrap. \
                 Sem a jail, só abrem agentes os projetos com JAIL_ENABLED=\"false\". Veja o \
                 README.md."
            )
        );
    }
}
