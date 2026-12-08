//! The long texts of the stage forms in `$EDITOR` (NS-35), as the old menu of the stages did
//! (`read_via_editor`, removed with its script in the NS-75): the TUI is suspended
//! (terminal::run_suspended, the path the old bin/nick-init took until the NS-82, with the nick
//! immune to Ctrl+C and Ctrl+\ meanwhile), the editor opens on a temporary file, and its content
//! comes back without the final line breaks (`$(cat ...)`). Running it goes through the
//! `EditorRunner` trait, so the TUI state (app.rs) is tested with a fake one.
//!
//! The editor is `$EDITOR`, or nano when it is not set or empty (`${EDITOR:-nano}`). Since the
//! NS-83 its value is the start of a script of sh, as git does (`$EDITOR "$@"`): `EDITOR="code -w"`
//! is the program code with -w, and a path with spaces needs quotes in the value. sh is the only
//! program the nick starts with a shell (tests/agent.rs checks the sources); until the NS-83 it
//! was bash, with the value as one program, never split.

use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::process::Command;

use crate::terminal::{self, IgnoreTerminalSignals, InputGate, TerminalGuard};

/// The editor of `${EDITOR:-nano}`: `editor` (the value of EDITOR) when set and not empty, nano
/// otherwise.
pub fn editor_of(editor: Option<&OsStr>) -> OsString {
    match editor.filter(|value| !value.is_empty()) {
        Some(value) => value.to_os_string(),
        None => OsString::from("nano"),
    }
}

/// How an edit ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorOutcome {
    /// The file was saved with this text (the final line breaks dropped).
    Text(String),
    /// The file was left empty (size 0): `read_via_editor` asks again.
    Empty,
    /// The editor could not be run (or the text could not be read): why.
    Failed { editor: String, error: String },
}

/// Opens the editor on `text` for the field `label`.
pub trait EditorRunner {
    fn edit(&mut self, label: &str, text: &str) -> EditorOutcome;
}

/// The real runner: on the normal terminal, with the input thread paused.
pub struct TerminalEditorRunner<'a> {
    guard: &'a mut TerminalGuard,
    gate: &'a InputGate,
    editor: OsString,
    /// A failure to enter the TUI again, for the loop to end with it.
    pub error: Option<io::Error>,
}

impl<'a> TerminalEditorRunner<'a> {
    /// `editor` is the value of EDITOR (main.rs reads the environment).
    pub fn new(
        guard: &'a mut TerminalGuard,
        gate: &'a InputGate,
        editor: Option<&OsStr>,
    ) -> TerminalEditorRunner<'a> {
        TerminalEditorRunner {
            guard,
            gate,
            editor: editor_of(editor),
            error: None,
        }
    }
}

impl EditorRunner for TerminalEditorRunner<'_> {
    fn edit(&mut self, label: &str, text: &str) -> EditorOutcome {
        let editor = self.editor.clone();
        match terminal::run_suspended(self.guard, self.gate, || run_editor(&editor, label, text)) {
            Ok(outcome) => outcome,
            Err(err) => {
                let outcome = failed(&editor, err.to_string());
                self.error = Some(err);
                outcome
            }
        }
    }
}

fn failed(editor: &OsStr, error: String) -> EditorOutcome {
    EditorOutcome::Failed {
        editor: editor.to_string_lossy().into_owned(),
        error,
    }
}

/// Runs `editor` (the start of a script of sh, as in git: NS-83) on a temporary file with `text`,
/// on the terminal as it is (inherited), immune to Ctrl+C and Ctrl+\ (`IgnoreTerminalSignals`),
/// and reads the file back. The temporary file is always removed (`NamedTempFile`). No "Pressione
/// Enter" on the way back: the editor is interactive, and the script does not wait either.
pub fn run_editor(editor: &OsStr, label: &str, text: &str) -> EditorOutcome {
    let _immune = IgnoreTerminalSignals::new();
    println!(
        "{label} — abrindo {} (salve e feche o editor para continuar).",
        editor.to_string_lossy()
    );
    let _ = io::stdout().flush();
    let mut file = match tempfile::NamedTempFile::new() {
        Ok(file) => file,
        Err(err) => return failed(editor, err.to_string()),
    };
    if let Err(err) = file.write_all(text.as_bytes()).and_then(|()| file.flush()) {
        return failed(editor, err.to_string());
    }
    // $0 is the editor (sh uses it in its messages); $1 is the file. The value of EDITOR is the
    // start of the script, as git does (`$EDITOR "$@"`): "code -w" is the program code with -w.
    // sh exits with 127 for a command that is not there and 126 for one it cannot execute. Its
    // stderr is not redirected: it would hide the errors of the editor itself (NS-83, D3).
    let mut script = OsString::from(editor);
    script.push(" \"$@\"");
    let status = Command::new("sh")
        .arg("-c")
        .arg(script)
        .arg(editor)
        .arg(file.path())
        .status();
    match status {
        Err(err) => return failed(editor, err.to_string()),
        Ok(status) => match status.code() {
            Some(0) => {}
            Some(127) => return failed(editor, "comando não encontrado".into()),
            Some(126) => return failed(editor, "não dá para executá-lo".into()),
            Some(code) => return failed(editor, format!("ele saiu com o código {code}")),
            None => return failed(editor, "ele foi interrompido".into()),
        },
    }
    // Read by path: an editor may replace the file (write to a new one and rename it).
    let bytes = match std::fs::read(file.path()) {
        Ok(bytes) => bytes,
        Err(err) => return failed(editor, err.to_string()),
    };
    if bytes.is_empty() {
        return EditorOutcome::Empty;
    }
    match String::from_utf8(bytes) {
        Ok(text) => EditorOutcome::Text(text.trim_end_matches('\n').to_string()),
        Err(_) => failed(editor, "o texto não é UTF-8".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_editor_is_editor_or_nano() {
        assert_eq!(editor_of(None), "nano");
        assert_eq!(editor_of(Some(OsStr::new(""))), "nano");
        assert_eq!(editor_of(Some(OsStr::new("vim"))), "vim");
        // Never split here: sh splits it, as git does (NS-83).
        assert_eq!(editor_of(Some(OsStr::new("code -w"))), "code -w");
    }

    /// A fake editor: a script that runs `body` with the file in $1.
    fn fake(dir: &std::path::Path, name: &str, body: &str) -> OsString {
        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path.into_os_string()
    }

    #[test]
    fn the_text_comes_back_without_the_final_line_breaks() {
        let tmp = tempfile::tempdir().unwrap();
        let editor = fake(
            tmp.path(),
            "ed",
            "printf '  linha 1\\nlinha 2  \\n\\n\\n' > \"$1\"",
        );
        assert_eq!(
            run_editor(&editor, "Descrição", ""),
            EditorOutcome::Text("  linha 1\nlinha 2  ".into())
        );
    }

    #[test]
    fn an_empty_file_is_empty_and_the_current_text_is_offered() {
        let tmp = tempfile::tempdir().unwrap();
        let editor = fake(tmp.path(), "ed", ": > \"$1\"");
        assert_eq!(run_editor(&editor, "D", "antes"), EditorOutcome::Empty);
        // The current text is in the file the editor opens.
        let seen = tmp.path().join("seen");
        let editor = fake(
            tmp.path(),
            "ed2",
            &format!("cp \"$1\" '{}'; echo depois > \"$1\"", seen.display()),
        );
        assert_eq!(
            run_editor(&editor, "D", "texto atual"),
            EditorOutcome::Text("depois".into())
        );
        assert_eq!(fs::read_to_string(&seen).unwrap(), "texto atual");
    }

    #[test]
    fn the_temporary_file_is_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let path_log = tmp.path().join("path");
        let editor = fake(
            tmp.path(),
            "ed",
            &format!("echo \"$1\" > '{}'; echo x > \"$1\"", path_log.display()),
        );
        run_editor(&editor, "D", "");
        let used = fs::read_to_string(&path_log).unwrap();
        assert!(!std::path::Path::new(used.trim()).exists(), "{used}");
    }

    #[test]
    fn an_editor_that_does_not_open_fails_with_why() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("nao-existe").into_os_string();
        assert_eq!(
            run_editor(&missing, "D", ""),
            EditorOutcome::Failed {
                editor: missing.to_string_lossy().into_owned(),
                error: "comando não encontrado".into()
            }
        );
        // NS-83 (D1): a program with an argument that is not there; the editor of the message is
        // the whole value of EDITOR.
        let mut missing_with_argument = missing.clone();
        missing_with_argument.push(" -w");
        assert_eq!(
            run_editor(&missing_with_argument, "D", ""),
            EditorOutcome::Failed {
                editor: missing_with_argument.to_string_lossy().into_owned(),
                error: "comando não encontrado".into()
            }
        );
        // A file that cannot be executed.
        let not_executable = tmp.path().join("sem-permissao");
        fs::write(&not_executable, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&not_executable, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            run_editor(not_executable.as_os_str(), "D", ""),
            EditorOutcome::Failed { error, .. } if error == "não dá para executá-lo"
        ));
        let exits = fake(tmp.path(), "ed", "exit 3");
        assert!(matches!(
            run_editor(&exits, "D", ""),
            EditorOutcome::Failed { error, .. } if error == "ele saiu com o código 3"
        ));
        let latin1 = fake(tmp.path(), "ed2", "printf '\\xe9\\n' > \"$1\"");
        assert!(matches!(
            run_editor(&latin1, "D", ""),
            EditorOutcome::Failed { error, .. } if error == "o texto não é UTF-8"
        ));
    }

    /// A fake editor that writes each of its arguments in a line of `log` and `text` in the
    /// file, its last argument.
    fn logging_fake(dir: &std::path::Path, log: &std::path::Path, text: &str) -> OsString {
        fake(
            dir,
            "ed",
            &format!(
                "printf '%s\\n' \"$@\" > '{}'\nfor last; do :; done\nprintf '{text}' > \"$last\"",
                log.display()
            ),
        )
    }

    /// NS-83 (A1, D1): the value of EDITOR is the start of a script of sh, as in git: its
    /// arguments come before the file.
    #[test]
    fn an_editor_with_arguments_gets_them_before_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("args");
        let mut editor = logging_fake(tmp.path(), &log, "com argumentos\\n");
        editor.push(" --wait -n");
        assert_eq!(
            run_editor(&editor, "D", ""),
            EditorOutcome::Text("com argumentos".into())
        );
        let args = fs::read_to_string(&log).unwrap();
        let args: Vec<&str> = args.lines().collect();
        assert_eq!(args.len(), 3, "{args:?}");
        assert_eq!(&args[..2], ["--wait", "-n"]);
        assert!(
            args[2].starts_with(&std::env::temp_dir().to_string_lossy().into_owned()),
            "the temporary file: {args:?}"
        );
    }

    /// NS-83 (A1): the arguments follow the quotes of sh, as in git.
    #[test]
    fn the_arguments_follow_the_quotes_of_sh() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("args");
        let mut editor = logging_fake(tmp.path(), &log, "x");
        editor.push(" -c 'a b'");
        assert_eq!(
            run_editor(&editor, "D", ""),
            EditorOutcome::Text("x".into())
        );
        let args = fs::read_to_string(&log).unwrap();
        let args: Vec<&str> = args.lines().collect();
        assert_eq!(&args[..2], ["-c", "a b"]);
        assert_eq!(args.len(), 3, "{args:?}");
    }
}
