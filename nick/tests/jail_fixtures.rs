//! The texts of the jail captured from the old bash library (NS-80):
//! bin/tests/fixtures/jail/<group>/<scenario>, captured by a script that ran lib/jail/jail.sh
//! (.nick/docs/NS-80/jail_capture.sh), before the library left. Each file is compared here with the
//! Rust of src/jail/ given the same input, so the Rust is never checked against itself; the dir has
//! no file out of the table below.
//!
//! What depends on the machine is a marker in the files, put back here: `<HOME>` (the home of the
//! case), `<hosts padrão>` (the nick's own list: in options/ one line in the place of the
//! `--allow-host <host>` pairs, in notice/ in the place of `h1, h2, ...`) and `<requisitos>` (the
//! requirements list that ends a check error, covered by requirements/).
//!
//! The bash oracle is gone: a text changed on purpose (an option, a notice, a message) is changed
//! in these files by hand, and the diff of git shows the change (ABOUT.md, "Migração para Rust: a
//! jail (NS-80)"). Adding a host to src/jail/allow_hosts.txt changes no file here (the marker).

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use nick::agents::Engine;
use nick::jail::{self, Env};

/// The dir of the captured texts.
fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../bin/tests/fixtures/jail")
}

fn read(file: &str) -> Vec<u8> {
    fs::read(fixtures_dir().join(file)).unwrap_or_else(|err| panic!("{file}: {err}"))
}

/// Every file under the dir of the captured texts, relative to it.
fn files_on_disk() -> BTreeSet<String> {
    fn walk(dir: &Path, base: &Path, out: &mut BTreeSet<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, base, out);
            } else {
                out.insert(path.strip_prefix(base).unwrap().display().to_string());
            }
        }
    }
    let mut files = BTreeSet::new();
    walk(&fixtures_dir(), &fixtures_dir(), &mut files);
    files
}

/// `text` with every `from` as `to`.
fn replace(text: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        if text[at..].starts_with(from) {
            out.extend_from_slice(to);
            at += from.len();
        } else {
            out.push(text[at]);
            at += 1;
        }
    }
    out
}

fn show(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The options as the old jail_options printed them: one per line.
fn lines_of(options: &[OsString]) -> Vec<u8> {
    let mut out = Vec::new();
    for option in options {
        out.extend_from_slice(option.as_bytes());
        out.push(b'\n');
    }
    out
}

/// The `--allow-host` lines of the nick's own list (the `<hosts padrão>` of options/).
fn hosts_lines() -> Vec<u8> {
    let mut out = Vec::new();
    for host in jail::nick_hosts().split(|byte| *byte == b' ') {
        out.extend_from_slice(b"--allow-host\n");
        out.extend_from_slice(host);
        out.push(b'\n');
    }
    out
}

/// A home of a case, with `dirs` made in it.
fn home_with(tmp: &Path, name: &str, dirs: &[&str]) -> PathBuf {
    let home = tmp.join(name);
    fs::create_dir_all(&home).unwrap();
    for dir in dirs {
        fs::create_dir_all(home.join(dir)).unwrap();
    }
    home
}

fn env_of(home: Option<&Path>, browsers: Option<&Path>) -> Env {
    Env {
        home: home.map(|home| home.as_os_str().to_owned()),
        playwright_browsers_path: browsers.map(|dir| dir.as_os_str().to_owned()),
        tmpdir: None,
    }
}

/// The levels of JAIL_CLIPBOARD of the captures, by the name in the file ("vazio" is "", "xyz" an
/// invalid value).
const LEVELS: [(&str, &str); 5] = [
    ("restrito", "restrito"),
    ("medio", "medio"),
    ("vazio", ""),
    ("brando", "brando"),
    ("xyz", "xyz"),
];

/// The files of options/, each compared with `jail::options`.
fn check_options(seen: &mut BTreeSet<String>) {
    let tmp = tempfile::tempdir().unwrap();
    let mut cases: Vec<(String, Vec<OsString>, Option<PathBuf>)> = Vec::new();
    for (name, value) in LEVELS {
        let home = home_with(tmp.path(), &format!("{name}_nada"), &[]);
        let env = env_of(Some(&home), None);
        cases.push((
            format!("options/{name}_nada.txt"),
            jail::options(value.as_bytes(), b"", b"", &env),
            Some(home),
        ));
        let home = home_with(
            tmp.path(),
            &format!("{name}_tudo"),
            &[".pyenv", ".nvm", ".cache/ms-playwright"],
        );
        let env = env_of(Some(&home), None);
        cases.push((
            format!("options/{name}_tudo.txt"),
            jail::options(
                value.as_bytes(),
                b"mcp.atlassian.com mcp.sentry.dev",
                b"54320 6379",
                &env,
            ),
            Some(home),
        ));
    }
    // An empty HOME: no toolchain, and the browsers of PLAYWRIGHT_BROWSERS_PATH, which exist, don't
    // come in (the destination is in the home).
    let browsers = home_with(tmp.path(), "browsers_fora_do_home", &[]);
    let env = env_of(Some(Path::new("")), Some(&browsers));
    cases.push((
        "options/medio_home_vazio.txt".into(),
        jail::options(b"medio", b"x.io", b"1", &env),
        None,
    ));
    let home = home_with(
        tmp.path(),
        "playwright_env",
        &[".cache/ms-playwright", "outro/navegadores"],
    );
    let env = env_of(Some(&home), Some(&home.join("outro/navegadores")));
    cases.push((
        "options/medio_playwright_env.txt".into(),
        jail::options(b"medio", b"", b"", &env),
        Some(home),
    ));
    for (file, options, home) in cases {
        let mut expected = replace(&read(&file), "<hosts padrão>\n".as_bytes(), &hosts_lines());
        if let Some(home) = home {
            expected = replace(&expected, b"<HOME>", home.as_os_str().as_bytes());
        }
        let actual = lines_of(&options);
        assert_eq!(show(&actual), show(&expected), "{file}");
        assert!(seen.insert(file));
    }
}

/// The files of notice/ (toolchains × hosts × ports × Playwright), each compared with
/// `jail::agent_notice`, for each engine (NS-70): the captured ones are of Claude, and the ones
/// ending in `_codex` of Codex (the captured text with the three mentions of claude swapped).
fn check_notice(seen: &mut BTreeSet<String>) {
    for (engine, suffix) in [(Engine::Claude, ""), (Engine::Codex, "_codex")] {
        check_notice_of(engine, suffix, seen);
    }
}

fn check_notice_of(engine: Engine, suffix: &str, seen: &mut BTreeSet<String>) {
    let tmp = tempfile::tempdir().unwrap();
    let docs = replace(&jail::nick_hosts(), b" ", b", ");
    for toolchains in ["sem", "com"] {
        for hosts in ["sem", "com"] {
            for ports in ["sem", "com"] {
                for browsers in ["sem", "com"] {
                    let name = format!(
                        "toolchains-{toolchains}_hosts-{hosts}_portas-{ports}_playwright-{browsers}"
                    );
                    let mut dirs = Vec::new();
                    if toolchains == "com" {
                        dirs.extend([".pyenv", ".local/share/uv/python"]);
                    }
                    if browsers == "com" {
                        dirs.push(".cache/ms-playwright");
                    }
                    let home = home_with(tmp.path(), &name, &dirs);
                    let hosts: &[u8] = match hosts {
                        "com" => b"mcp.atlassian.com mcp.sentry.dev",
                        _ => b"",
                    };
                    let ports: &[u8] = match ports {
                        "com" => b"54320 6379",
                        _ => b"",
                    };
                    let file = format!("notice/{name}{suffix}.txt");
                    let expected = replace(&read(&file), "<hosts padrão>".as_bytes(), &docs);
                    let actual =
                        jail::agent_notice(engine, hosts, ports, &[], &env_of(Some(&home), None));
                    assert_eq!(show(&actual), show(&expected), "{file}");
                    assert!(seen.insert(file));
                }
            }
        }
    }
}

/// The files of status/, each compared with `jail::status_line`.
fn check_status(seen: &mut BTreeSet<String>) {
    let mut cases: Vec<(String, Vec<u8>)> = vec![(
        "status/desligada.txt".into(),
        jail::status_line(b"false", b"brando", b"", false),
    )];
    for (name, value) in LEVELS {
        cases.push((
            format!("status/{name}_sem_landlock.txt"),
            jail::status_line(b"true", value.as_bytes(), b"", false),
        ));
        cases.push((
            format!("status/{name}_landlock_completo.txt"),
            jail::status_line(b"true", value.as_bytes(), b"completo", false),
        ));
    }
    // Captured in a pseudo-terminal (script): the color is on, but with NO_COLOR.
    cases.push((
        "status/brando_cor.txt".into(),
        jail::status_line(b"true", b"brando", b"parcial", true),
    ));
    cases.push((
        "status/brando_no_color.txt".into(),
        jail::status_line(b"true", b"brando", b"parcial", false),
    ));
    cases.push((
        "status/medio_cor.txt".into(),
        jail::status_line(b"true", b"medio", b"parcial", true),
    ));
    for (file, actual) in cases {
        assert_eq!(show(&actual), show(&read(&file)), "{file}");
        assert!(seen.insert(file));
    }
}

/// The pairs of landlock/: the output of ai-jail (`.saida`) and its state (`.estado`, with the
/// line break of the echo), compared with `jail::landlock_state`.
fn check_landlock(seen: &mut BTreeSet<String>) {
    for name in [
        "completo",
        "parcial",
        "parcial_abi",
        "inativo",
        "inativo_kernel",
        "falhou",
        "nao_identificado",
        "sem_linha",
        "detalhe_antes",
        "so_detalhes",
        "ai_jail_320",
        "vazia",
    ] {
        let output = format!("landlock/{name}.saida");
        let state = format!("landlock/{name}.estado");
        let actual = format!("{}\n", jail::landlock_state(&read(&output)));
        assert_eq!(actual, show(&read(&state)), "{state}");
        assert!(seen.insert(output));
        assert!(seen.insert(state));
    }
}

/// The os-release files of the captures, by the name of the distribution in the file.
fn os_release_of(distro: &str) -> Option<&'static [u8]> {
    Some(match distro {
        "arch" => b"NAME=\"Arch Linux\"\nID=arch\n",
        "debian" => b"NAME=\"Debian GNU/Linux\"\nID=debian\n",
        "ubuntu" => b"NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n",
        "fedora" => b"NAME=\"Fedora Linux\"\nID=fedora\n",
        "rhel" => b"NAME=\"Rocky Linux\"\nID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n",
        "outra" => b"NAME=\"Alpine Linux\"\nID=alpine\n",
        _ => return None,
    })
}

/// ai-jail by the state in the file name: the fake answered `ai-jail <version>` to `--version`.
fn ai_jail_of(state: &str) -> jail::AiJail {
    let version = match state {
        "ok" => "3.2.0",
        "antigo" => "2.14.0",
        "ilegivel" => "3.x",
        _ => return jail::AiJail::Missing,
    };
    jail::AiJail::Found {
        code: 0,
        stdout: format!("ai-jail {version}").into_bytes(),
    }
}

const AI_JAIL_STATES: [&str; 4] = ["ok", "falta", "antigo", "ilegivel"];

/// The files of requirements/ (platform × ai-jail × bwrap), each compared with
/// `jail::requirements`.
fn check_requirements(seen: &mut BTreeSet<String>) {
    let mut cases: Vec<(String, Vec<u8>)> = Vec::new();
    for distro in [
        "arch",
        "debian",
        "ubuntu",
        "fedora",
        "rhel",
        "outra",
        "sem-os-release",
    ] {
        for state in AI_JAIL_STATES {
            for bwrap in ["ok", "falta"] {
                cases.push((
                    format!("requirements/linux-{distro}_ai-jail-{state}_bwrap-{bwrap}.txt"),
                    jail::requirements(
                        b"Linux",
                        os_release_of(distro),
                        &ai_jail_of(state),
                        bwrap == "ok",
                    ),
                ));
            }
        }
    }
    for (name, system) in [
        ("macos", "Darwin"),
        ("outro", "MINGW64_NT-10.0"),
        ("uname-vazio", ""),
    ] {
        for state in AI_JAIL_STATES {
            cases.push((
                format!("requirements/{name}_ai-jail-{state}.txt"),
                jail::requirements(
                    system.as_bytes(),
                    os_release_of("arch"),
                    &ai_jail_of(state),
                    true,
                ),
            ));
        }
    }
    for (file, actual) in cases {
        assert_eq!(show(&actual), show(&read(&file)), "{file}");
        assert!(seen.insert(file));
    }
}

/// The fake ai-jail of the captures: `--version` prints `ai-jail <version>` (nothing with `None`)
/// and exits with `version_rc`; the check prints `stderr` on its stderr and exits with `rc`.
/// Written by a child `sh` (a file open for writing in this process could be inherited by a
/// concurrent fork and make running it fail with ETXTBSY).
fn fake_ai_jail(dir: &Path, version: Option<&str>, version_rc: i32, stderr: &str, rc: i32) {
    use std::io::Write;
    fs::create_dir_all(dir).unwrap();
    let quote = |value: &str| format!("'{}'", value.replace('\'', r"'\''"));
    let print_version = match version {
        Some(version) => format!("printf 'ai-jail %s\\n' {}", quote(version)),
        None => ":".to_string(),
    };
    let print_stderr = if stderr.is_empty() {
        ":".to_string()
    } else {
        format!("printf '%s\\n' {} >&2", quote(stderr))
    };
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then {print_version}; exit {version_rc}; fi\n{print_stderr}\nexit {rc}\n"
    );
    let file = dir.join("ai-jail");
    let mut child = std::process::Command::new("/bin/sh")
        .args([
            "-c",
            "cat > \"$1.new\" && chmod 755 \"$1.new\" && mv -f \"$1.new\" \"$1\"",
            "sh",
        ])
        .arg(&file)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}

/// One case of errors/: the keys and the fake ai-jail (None: none in the PATH).
struct ErrorCase {
    name: &'static str,
    clipboard: &'static str,
    hosts: &'static str,
    ports: &'static str,
    shared: &'static str,
    jail: Option<(Option<&'static str>, i32, &'static str, i32)>,
    tmpdir_missing: bool,
}

const fn error_case(name: &'static str) -> ErrorCase {
    ErrorCase {
        name,
        clipboard: "",
        hosts: "",
        ports: "",
        shared: "false",
        jail: Some((Some("3.2.0"), 0, "", 0)),
        tmpdir_missing: false,
    }
}

/// The files of errors/, each compared with the `Err` of `jail::check`, `<requisitos>` being the
/// requirements of the same machine.
fn check_errors(seen: &mut BTreeSet<String>) {
    let cases = [
        ErrorCase {
            clipboard: "total",
            ..error_case("clipboard_invalido")
        },
        ErrorCase {
            clipboard: "brando\x1b[2J",
            ..error_case("clipboard_controle")
        },
        ErrorCase {
            ports: "abc 70000",
            ..error_case("portas_invalidas")
        },
        ErrorCase {
            ports: "54320 6379 54320",
            ..error_case("portas_repetidas")
        },
        ErrorCase {
            ports: "54320\x1b[2J",
            ..error_case("portas_controle")
        },
        ErrorCase {
            hosts: "mcp.sentry.dev https://docs.djangoproject.com",
            ..error_case("host_invalido")
        },
        ErrorCase {
            hosts: "x.io\x1b[2J",
            ..error_case("host_controle")
        },
        ErrorCase {
            jail: None,
            ..error_case("ai_jail_ausente")
        },
        ErrorCase {
            jail: None,
            shared: "true",
            ..error_case("ai_jail_ausente_compartilhado")
        },
        ErrorCase {
            jail: Some((Some("2.14.0"), 0, "", 0)),
            ..error_case("versao_antiga")
        },
        ErrorCase {
            jail: Some((Some("4.0.0"), 0, "", 0)),
            shared: "true",
            ..error_case("versao_nova_serie")
        },
        ErrorCase {
            jail: Some((Some("3.x"), 0, "", 0)),
            ..error_case("versao_ilegivel")
        },
        ErrorCase {
            jail: Some((Some("3.2.0"), 1, "", 0)),
            ..error_case("versao_codigo")
        },
        ErrorCase {
            jail: Some((None, 0, "", 0)),
            ..error_case("versao_sem_saida")
        },
        ErrorCase {
            jail: Some((Some("3.2.0\x1b[2J"), 0, "", 0)),
            ..error_case("versao_controle")
        },
        ErrorCase {
            tmpdir_missing: true,
            ..error_case("mktemp")
        },
        ErrorCase {
            jail: Some((
                Some("3.2.0"),
                0,
                "primeira \x1b[2J linha\nsegunda \x1b[2J linha",
                1,
            )),
            ..error_case("saida_controle")
        },
        ErrorCase {
            jail: Some((Some("3.2.0"), 0, "", 1)),
            ..error_case("saida_vazia")
        },
        ErrorCase {
            jail: Some((
                Some("3.2.0"),
                0,
                "bwrap: setting up uid map: Permission denied\n\n  outra linha",
                1,
            )),
            shared: "true",
            ..error_case("saida_multilinha")
        },
    ];
    let tmp = tempfile::tempdir().unwrap();
    for case in cases {
        let root = tmp.path().join(case.name);
        let home = home_with(&root, "home", &[]);
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        if let Some((version, version_rc, stderr, rc)) = case.jail {
            fake_ai_jail(&bin, version, version_rc, stderr, rc);
        }
        let tmpdir = if case.tmpdir_missing {
            root.join("nao-existe")
        } else {
            home_with(&root, "tmp", &[])
        };
        let env = Env {
            home: Some(home.into_os_string()),
            playwright_browsers_path: None,
            tmpdir: Some(tmpdir.into_os_string()),
        };
        let probe = jail::Probe {
            path: Some(bin.into_os_string()),
            os_release: root.join("os-release"),
        };
        let input = jail::CheckInput {
            enabled: b"true",
            clipboard: case.clipboard.as_bytes(),
            hosts: case.hosts.as_bytes(),
            ports: case.ports.as_bytes(),
            conf_path: "/proj/um projeto/.nick/nick.conf".as_bytes(),
            shared: case.shared.as_bytes(),
        };
        let file = format!("errors/{}.txt", case.name);
        let Err(actual) = jail::check(&input, &env, &probe) else {
            panic!("{file}: the check passed");
        };
        let expected = replace(
            &read(&file),
            "<requisitos>\n".as_bytes(),
            &probe.requirements(),
        );
        assert_eq!(show(&actual), show(&expected), "{file}");
        assert!(seen.insert(file));
    }
}

#[test]
fn every_captured_text_is_the_one_of_the_rust() {
    let mut seen = BTreeSet::new();
    check_options(&mut seen);
    check_notice(&mut seen);
    check_status(&mut seen);
    check_landlock(&mut seen);
    check_requirements(&mut seen);
    check_errors(&mut seen);
    let on_disk = files_on_disk();
    let out_of_the_table: Vec<&String> = on_disk.difference(&seen).collect();
    assert!(
        out_of_the_table.is_empty(),
        "files out of the table: {out_of_the_table:?}"
    );
    let missing: Vec<&String> = seen.difference(&on_disk).collect();
    assert!(missing.is_empty(), "missing files: {missing:?}");
}
