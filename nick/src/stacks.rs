//! The library of code quality by stack (NS-92, pilotos do nick e do siga): one short template
//! per stack, only widely accepted good practices, each with its source. The Tech Leader of a
//! migration copies the templates of the stacks of the project into its `QUALITY.md`; the rules
//! a project decided for itself stay in it, never here.
use std::path::Path;

/// A stack of the library.
#[derive(Debug, PartialEq, Eq)]
pub struct Stack {
    /// The id, also the name of its template in `src/stacks/`.
    pub name: &'static str,
    /// The section of the `QUALITY.md`: title, "Vale para:", rules and source.
    pub text: &'static str,
    /// The stacks it builds on, which come with it (Django brings Python).
    pub bases: &'static [&'static str],
    /// The words of a STACK_DESCRIPTION that name it, in lower case, matched as whole words.
    pub aliases: &'static [&'static str],
}

/// The library, in the order its sections go to the `QUALITY.md`.
pub const ALL: &[Stack] = &[
    stack("python", include_str!("stacks/python.md"), &[], &["python"]),
    stack(
        "pytest",
        include_str!("stacks/pytest.md"),
        &["python"],
        &["pytest"],
    ),
    stack(
        "django",
        include_str!("stacks/django.md"),
        &["python"],
        &["django"],
    ),
    stack(
        "drf",
        include_str!("stacks/drf.md"),
        &["django"],
        &["django rest framework", "djangorestframework", "drf"],
    ),
    stack(
        "django-tenants",
        include_str!("stacks/django-tenants.md"),
        &["django", "postgresql"],
        &["django tenants"],
    ),
    stack(
        "javascript",
        include_str!("stacks/javascript.md"),
        &[],
        &["javascript", "js"],
    ),
    stack(
        "typescript",
        include_str!("stacks/typescript.md"),
        &["javascript"],
        &["typescript"],
    ),
    stack(
        "react",
        include_str!("stacks/react.md"),
        &["javascript"],
        &["react"],
    ),
    stack(
        "tailwind",
        include_str!("stacks/tailwind.md"),
        &[],
        &["tailwind", "tailwindcss"],
    ),
    stack("rust", include_str!("stacks/rust.md"), &[], &["rust"]),
    stack(
        "ratatui",
        include_str!("stacks/ratatui.md"),
        &["rust"],
        &["ratatui"],
    ),
    stack(
        "bash",
        include_str!("stacks/bash.md"),
        &[],
        &["bash", "shell script"],
    ),
    stack("sql", include_str!("stacks/sql.md"), &[], &["sql"]),
    stack(
        "postgresql",
        include_str!("stacks/postgresql.md"),
        &["sql"],
        &["postgresql", "postgres"],
    ),
    stack(
        "sqlite",
        include_str!("stacks/sqlite.md"),
        &["sql"],
        &["sqlite", "rusqlite"],
    ),
    stack(
        "prompts",
        include_str!("stacks/prompts.md"),
        &[],
        &["templates markdown", "prompt", "prompts"],
    ),
    stack(
        "agent-permissions",
        include_str!("stacks/agent-permissions.md"),
        &[],
        &["claude code", "codex"],
    ),
];

const fn stack(
    name: &'static str,
    text: &'static str,
    bases: &'static [&'static str],
    aliases: &'static [&'static str],
) -> Stack {
    Stack {
        name,
        text,
        bases,
        aliases,
    }
}

/// Folders whose files never show a stack of the project: dependencies and builds.
const IGNORED_FOLDERS: &[&str] = &["node_modules", "venv", "target", "dist", "build"];

/// The stack of id `name`.
pub fn by_name(name: &str) -> Option<&'static Stack> {
    ALL.iter().find(|stack| stack.name == name)
}

/// The names of `ALL` that pass `keep`, in its order.
fn in_order(keep: impl Fn(&str) -> bool) -> Vec<&'static str> {
    ALL.iter()
        .map(|stack| stack.name)
        .filter(|name| keep(name))
        .collect()
}

/// The stacks a STACK_DESCRIPTION names, without their bases, in the order of `ALL`.
pub fn from_description(description: &str) -> Vec<&'static str> {
    // Words joined by single spaces, between spaces, so an alias matches only whole words.
    let words: Vec<String> = description
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect();
    let text = format!(" {} ", words.join(" "));
    in_order(|name| {
        by_name(name).is_some_and(|stack| {
            stack
                .aliases
                .iter()
                .any(|alias| text.contains(&format!(" {alias} ")))
        })
    })
}

/// What the files of a project hold, read at its root and one folder down.
#[derive(Default)]
struct Files {
    /// The text of the dependency files of Python, in lower case.
    python: Option<String>,
    /// The text of the `package.json` files, in lower case.
    node: Option<String>,
    /// The text of the `Cargo.toml` files, in lower case.
    cargo: Option<String>,
    manage: bool,
    pytest: bool,
    tsconfig: bool,
    shell: bool,
    /// A folder named `templates` with a `${VAR}` in a `.md`.
    prompts: bool,
    /// `.claude/settings.json` with "permissions", or a `.rules` of the Codex with `prefix_rule(`.
    permissions: bool,
}

impl Files {
    fn read(project: &Path) -> Files {
        let mut files = Files::default();
        files.scan(project);
        files.agents(project);
        files.templates(&project.join("templates"));
        let Ok(entries) = std::fs::read_dir(project) else {
            return files;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if folder && !name.starts_with('.') && !IGNORED_FOLDERS.contains(&name.as_ref()) {
                files.scan(&entry.path());
                files.templates(&entry.path().join("templates"));
            }
        }
        files
    }

    /// Whether a `.md` of `folder` has a `${VAR}`: the templates of prompt.
    fn templates(&mut self, folder: &Path) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        self.prompts |= entries.flatten().any(|entry| {
            entry.path().extension().is_some_and(|ext| ext == "md")
                && std::fs::read_to_string(entry.path()).is_ok_and(|text| text.contains("${"))
        });
    }

    /// The rules of permission of the agents in the project: the settings of the Claude Code and
    /// the rules of the Codex.
    fn agents(&mut self, project: &Path) {
        let settings = std::fs::read_to_string(project.join(".claude/settings.json"))
            .is_ok_and(|text| text.contains("\"permissions\""));
        let rules = std::fs::read_dir(project.join(".codex/rules")).is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                entry.path().extension().is_some_and(|ext| ext == "rules")
                    && std::fs::read_to_string(entry.path())
                        .is_ok_and(|text| text.contains("prefix_rule("))
            })
        });
        self.permissions |= settings || rules;
    }

    /// Takes the files of one folder, without going down.
    fn scan(&mut self, folder: &Path) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy().to_string();
            let add = |slot: &mut Option<String>| {
                let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
                slot.get_or_insert_with(String::new)
                    .push_str(&text.to_lowercase());
            };
            match name.as_str() {
                "manage.py" => self.manage = true,
                "pytest.ini" | "conftest.py" => self.pytest = true,
                "tsconfig.json" => self.tsconfig = true,
                "pyproject.toml" | "setup.py" => add(&mut self.python),
                "package.json" => add(&mut self.node),
                "Cargo.toml" => add(&mut self.cargo),
                _ if name.starts_with("requirements") && name.ends_with(".txt") => {
                    add(&mut self.python)
                }
                _ if name.ends_with(".sh") => self.shell = true,
                _ => {}
            }
        }
    }

    fn shows(&self, name: &str) -> bool {
        let has = |text: &Option<String>, needle: &str| {
            text.as_deref().is_some_and(|text| text.contains(needle))
        };
        match name {
            "python" => self.python.is_some(),
            "pytest" => self.pytest || has(&self.python, "pytest"),
            "django" => self.manage || has(&self.python, "django"),
            "drf" => has(&self.python, "djangorestframework"),
            "django-tenants" => has(&self.python, "django-tenants"),
            "javascript" => self.node.is_some(),
            "typescript" => self.tsconfig || has(&self.node, "\"typescript\""),
            "react" => has(&self.node, "\"react\""),
            "tailwind" => has(&self.node, "\"tailwindcss\""),
            "rust" => self.cargo.is_some(),
            "ratatui" => has(&self.cargo, "ratatui"),
            "bash" => self.shell,
            "postgresql" => has(&self.python, "psycopg"),
            "sqlite" => has(&self.cargo, "rusqlite"),
            "prompts" => self.prompts,
            "agent-permissions" => self.permissions,
            _ => false,
        }
    }
}

/// The stacks the files of the project show, without their bases, in the order of `ALL`.
pub fn from_files(project: &Path) -> Vec<&'static str> {
    let files = Files::read(project);
    in_order(|name| files.shows(name))
}

/// `names` with the bases of each one, in the order of `ALL`.
fn with_bases(names: &[&'static str]) -> Vec<&'static str> {
    let mut chosen: Vec<&'static str> = Vec::new();
    let mut pending: Vec<&'static str> = names.to_vec();
    while let Some(name) = pending.pop() {
        if !chosen.contains(&name) {
            chosen.push(name);
            pending.extend(by_name(name).map_or(&[][..], |stack| stack.bases));
        }
    }
    in_order(|name| chosen.contains(&name))
}

/// The stacks chosen for a project and what the operator must know about the choice.
#[derive(Debug, PartialEq, Eq)]
pub struct Selection {
    /// The chosen stacks with their bases, in the order of `ALL`.
    pub stacks: Vec<&'static str>,
    /// The stacks the files show and the STACK_DESCRIPTION does not name.
    pub undescribed: Vec<&'static str>,
    /// The STACK_DESCRIPTION is empty.
    pub no_description: bool,
}

/// Chooses the stacks of a project: the ones its STACK_DESCRIPTION names and the ones its files
/// show, each with its bases.
pub fn select(project: &Path, description: &str) -> Selection {
    let described = with_bases(&from_description(description));
    let found = from_files(project);
    let undescribed: Vec<_> = found
        .iter()
        .copied()
        .filter(|name| !described.contains(name))
        .collect();
    let mut all = described.clone();
    all.extend(&undescribed);
    Selection {
        stacks: with_bases(&all),
        undescribed,
        no_description: description.trim().is_empty(),
    }
}

/// The warnings of a selection for the operator, in PT-BR; empty when there is nothing to say.
pub fn warnings(selection: &Selection) -> Vec<String> {
    let mut warnings = Vec::new();
    if selection.no_description {
        warnings.push(
            "A STACK_DESCRIPTION está vazia: as stacks vieram só dos arquivos do projeto."
                .to_string(),
        );
    } else if !selection.undescribed.is_empty() {
        let found = if selection.undescribed.len() == 1 {
            "achada"
        } else {
            "achadas"
        };
        warnings.push(format!(
            "A STACK_DESCRIPTION não cita {}, {found} nos arquivos do projeto.",
            selection.undescribed.join(", ")
        ));
    }
    if selection.stacks.is_empty() {
        warnings.push(
            "Nenhuma stack do projeto tem modelo de qualidade no nick: o QUALITY.md fica só com \
             as regras gerais e as do projeto."
                .to_string(),
        );
    }
    warnings
}

/// The file the Tech Leader of a migration reads: the stacks chosen and their templates.
pub fn document(selection: &Selection) -> String {
    let names = if selection.stacks.is_empty() {
        "nenhuma".to_string()
    } else {
        selection.stacks.join(", ")
    };
    let mut text = format!(
        "# Modelos de qualidade por stack\n\n\
         Gravado pelo nick ao abrir o Tech Leader da migração, pela STACK_DESCRIPTION e pelos \
         arquivos do projeto.\nCopie para o `QUALITY.md` a seção de cada stack que o projeto \
         usa, trocando o \"Vale para:\"\npelas pastas ou extensões dela. Uma stack do projeto \
         sem seção aqui não tem modelo no nick:\nliste-a na `regras-revisao.md`. Os outros \
         modelos vêm no fim, para a stack que você propuser na\n`STACK_DESCRIPTION`.\n\n\
         Stacks com modelo no nick: {names}.\n"
    );
    for warning in warnings(selection) {
        text.push_str(&format!("Aviso: {warning}\n"));
    }
    for name in &selection.stacks {
        if let Some(stack) = by_name(name) {
            text.push('\n');
            text.push_str(stack.text);
        }
    }
    text.push_str("\n# Outros modelos do nick\n");
    for stack in ALL
        .iter()
        .filter(|stack| !selection.stacks.contains(&stack.name))
    {
        text.push('\n');
        text.push_str(stack.text);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const SIGA: &str = "Django avançado, django-tenants, Django orm, Django CBV, Django auth, \
                        Bootstrap 5, PostgreSQL, JavaScript, pytest e TDD";

    #[test]
    fn every_stack_has_a_short_template_with_its_scope_and_its_source() {
        let names: Vec<_> = ALL.iter().map(|stack| stack.name).collect();
        assert_eq!(
            names,
            [
                "python",
                "pytest",
                "django",
                "drf",
                "django-tenants",
                "javascript",
                "typescript",
                "react",
                "tailwind",
                "rust",
                "ratatui",
                "bash",
                "sql",
                "postgresql",
                "sqlite",
                "prompts",
                "agent-permissions"
            ]
        );
        for stack in ALL {
            assert!(stack.text.starts_with("## "), "{}", stack.name);
            assert!(
                stack
                    .text
                    .contains("\n\nVale para: <pastas ou extensões do projeto>\n\n"),
                "{}",
                stack.name
            );
            assert!(stack.text.contains("\nFonte: "), "{}", stack.name);
            assert!(stack.text.len() <= 2048, "{}", stack.name);
            assert!(!stack.aliases.is_empty(), "{}", stack.name);
            for base in stack.bases {
                assert!(by_name(base).is_some(), "{} → {base}", stack.name);
            }
        }
    }

    /// The sites of the sources, the hosts between parentheses, open in the jail (the list of
    /// the nick or a subdomain of one of its hosts), so the agent can read them.
    #[test]
    fn the_sources_of_the_templates_open_in_the_jail() {
        let allowed = crate::jail::nick_hosts();
        let allowed = String::from_utf8_lossy(&allowed);
        let allowed: Vec<&str> = allowed.split(' ').collect();
        let mut hosts = Vec::new();
        for stack in ALL {
            let source = &stack.text[stack.text.find("\nFonte: ").unwrap()..];
            for group in source.split('(').skip(1) {
                let group = group.split(')').next().unwrap();
                for word in group.split([' ', ';', ',', '\n']) {
                    let host = word.split('/').next().unwrap();
                    if host.contains('.') && crate::jail::host_valid(host.as_bytes()) {
                        hosts.push((stack.name, host.to_string()));
                    }
                }
            }
        }
        assert!(hosts.len() >= 15, "{hosts:?}");
        for (name, host) in hosts {
            assert!(
                allowed
                    .iter()
                    .any(|ok| host == *ok || host.ends_with(&format!(".{ok}"))),
                "{name}: {host}"
            );
        }
    }

    #[test]
    fn the_description_names_stacks_by_whole_words_in_any_case() {
        assert_eq!(
            from_description(SIGA),
            [
                "pytest",
                "django",
                "django-tenants",
                "javascript",
                "postgresql"
            ]
        );
        assert_eq!(
            from_description("Bash (POSIX [ ], set -euo pipefail), shellcheck, Automações"),
            ["bash"]
        );
        assert_eq!(
            from_description("Rust, ratatui, rusqlite (SQLite), Django REST framework"),
            ["django", "drf", "rust", "ratatui", "sqlite"]
        );
        // The STACK_DESCRIPTION of the nick_secrets, but the substitution tool.
        assert_eq!(
            from_description(
                "Bash (POSIX [ ], set -euo pipefail), shellcheck, templates \
                 Markdown, Claude Code CLI, Automações"
            ),
            ["bash", "prompts", "agent-permissions"]
        );
        assert_eq!(
            from_description("Codex e prompts"),
            ["prompts", "agent-permissions"]
        );
        // Words inside other words name nothing: "tests", "reactive", "trust".
        assert!(from_description("tests reactive trust, TDD").is_empty());
        assert!(from_description("").is_empty());
    }

    #[test]
    fn the_files_of_the_project_show_its_stacks() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::write(p.join("manage.py"), "").unwrap();
        fs::write(
            p.join("requirements.txt"),
            "Django==5\ndjangorestframework\ndjango-tenants\npytest\npsycopg2-binary\n",
        )
        .unwrap();
        fs::create_dir_all(p.join("frontend")).unwrap();
        fs::write(
            p.join("frontend/package.json"),
            r#"{"dependencies": {"react": "19", "tailwindcss": "4"}, "devDependencies": {"typescript": "5"}}"#,
        )
        .unwrap();
        fs::create_dir_all(p.join("nick")).unwrap();
        fs::write(
            p.join("nick/Cargo.toml"),
            "[dependencies]\nratatui = \"0.29\"\nrusqlite = \"0.32\"\n",
        )
        .unwrap();
        fs::create_dir_all(p.join("install")).unwrap();
        fs::write(p.join("install/install.sh"), "").unwrap();
        assert_eq!(
            from_files(p),
            [
                "python",
                "pytest",
                "django",
                "drf",
                "django-tenants",
                "javascript",
                "typescript",
                "react",
                "tailwind",
                "rust",
                "ratatui",
                "bash",
                "postgresql",
                "sqlite"
            ]
        );
    }

    /// Templates of prompt (a folder `templates` with `${VAR}` in a `.md`, at the root or one
    /// folder down) and rules of permission of the agents (`.claude/settings.json` with
    /// "permissions", or a `.rules` of the Codex with `prefix_rule(`).
    #[test]
    fn the_files_show_templates_of_prompt_and_rules_of_permission() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::create_dir_all(p.join("auto_scrum/templates")).unwrap();
        let templates = p.join("auto_scrum").join("templates");
        fs::write(templates.join("plano.md"), "Ticket ${JIRA_ID}\n").unwrap();
        assert_eq!(from_files(p), ["prompts"]);
        fs::create_dir_all(p.join(".claude")).unwrap();
        fs::write(
            p.join(".claude/settings.json"),
            r#"{"permissions": {"deny": ["Bash(sudo *)"]}}"#,
        )
        .unwrap();
        assert_eq!(from_files(p), ["prompts", "agent-permissions"]);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::create_dir_all(p.join(".codex/rules")).unwrap();
        fs::write(
            p.join(".codex/rules/nick.rules"),
            "prefix_rule(pattern=[\"git\", \"push\"], decision=\"prompt\")\n",
        )
        .unwrap();
        assert_eq!(from_files(p), ["agent-permissions"]);
        // A templates folder without markers, or settings without permissions, show nothing.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::create_dir_all(p.join("templates")).unwrap();
        fs::write(p.join("templates").join("base.md"), "Sem marcador\n").unwrap();
        fs::create_dir_all(p.join(".claude")).unwrap();
        fs::write(p.join(".claude/settings.json"), r#"{"model": "x"}"#).unwrap();
        assert!(from_files(p).is_empty());
    }

    #[test]
    fn the_files_of_dependencies_and_hidden_folders_show_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        for folder in ["node_modules", "venv", ".venv", "target", ".git"] {
            fs::create_dir_all(p.join(folder)).unwrap();
            fs::write(p.join(folder).join("package.json"), r#"{"react": "1"}"#).unwrap();
            fs::write(p.join(folder).join("x.sh"), "").unwrap();
            fs::write(p.join(folder).join("Cargo.toml"), "").unwrap();
        }
        // Deeper than one folder is not looked at.
        fs::create_dir_all(p.join("a/b")).unwrap();
        fs::write(p.join("a/b/manage.py"), "").unwrap();
        assert!(from_files(p).is_empty());
        assert!(from_files(&p.join("missing")).is_empty());
    }

    #[test]
    fn the_selection_joins_description_and_files_with_their_bases() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::create_dir_all(p.join("frontend")).unwrap();
        fs::write(
            p.join("frontend/package.json"),
            r#"{"dependencies": {"react": "19", "typescript": "5"}}"#,
        )
        .unwrap();
        let selection = select(p, SIGA);
        assert_eq!(
            selection.stacks,
            [
                "python",
                "pytest",
                "django",
                "django-tenants",
                "javascript",
                "typescript",
                "react",
                "sql",
                "postgresql"
            ]
        );
        assert_eq!(selection.undescribed, ["typescript", "react"]);
        assert!(!selection.no_description);
        assert!(select(p, "  ").no_description);
    }

    #[test]
    fn the_operator_is_warned_of_what_the_nick_cannot_choose_for_sure() {
        let warned = |stacks: &[&'static str], undescribed: &[&'static str], empty: bool| {
            warnings(&Selection {
                stacks: stacks.to_vec(),
                undescribed: undescribed.to_vec(),
                no_description: empty,
            })
        };
        assert!(warned(&["python", "django"], &[], false).is_empty());
        assert_eq!(
            warned(&["javascript", "react"], &["react"], false),
            ["A STACK_DESCRIPTION não cita react, achada nos arquivos do projeto."]
        );
        assert_eq!(
            warned(&["bash"], &["bash"], true),
            ["A STACK_DESCRIPTION está vazia: as stacks vieram só dos arquivos do projeto."]
        );
        assert_eq!(
            warned(&[], &[], false),
            [
                "Nenhuma stack do projeto tem modelo de qualidade no nick: o QUALITY.md fica só \
                 com as regras gerais e as do projeto."
            ]
        );
    }

    #[test]
    fn the_document_brings_the_chosen_templates_in_order() {
        let selection = Selection {
            stacks: vec!["python", "django"],
            undescribed: vec![],
            no_description: false,
        };
        let text = document(&selection);
        assert!(text.starts_with("# Modelos de qualidade por stack\n\n"));
        assert!(text.contains("Stacks com modelo no nick: python, django.\n"));
        let python = text.find(by_name("python").unwrap().text).unwrap();
        let django = text.find(by_name("django").unwrap().text).unwrap();
        assert!(python < django);
        // Every other template comes after, so a stack the Tech Leader proposes has its text.
        let others = text.find("\n# Outros modelos do nick\n").unwrap();
        assert!(django < others);
        let react = text.find(by_name("react").unwrap().text).unwrap();
        assert!(react > others);
        assert_eq!(text.matches(by_name("python").unwrap().text).count(), 1);
        for stack in ALL {
            assert!(text.contains(stack.text), "{}", stack.name);
        }
        let none = document(&Selection {
            stacks: vec![],
            undescribed: vec![],
            no_description: true,
        });
        assert!(none.contains("Stacks com modelo no nick: nenhuma.\n"));
    }
}
