//! The ordered list of schema migrations (docs/regras/banco.md;
//! .nick/HISTORY.md, NS-31). Migration N (the item at index N-1) takes the database from version N-1 to N;
//! the version is `PRAGMA user_version`. A published migration is never edited: a mistake is
//! fixed by a new migration at the end of the list. A test pins the text of each published
//! migration, so editing one makes it fail.

/// Migration 1: the modules of the nick (only auto_scrum in this slice) and the projects of
/// each module. A project belongs to a module because the navigation is "the projects of the
/// module"; another module that uses the same directory registers it again.
pub const MIGRATION_1: &str = "\
CREATE TABLE modules (
    id   INTEGER PRIMARY KEY,
    key  TEXT NOT NULL UNIQUE,      -- stable identifier in the code: 'auto_scrum'
    name TEXT NOT NULL              -- what the screen shows: 'auto_scrum'
);
CREATE TABLE projects (
    id         INTEGER PRIMARY KEY,
    module_id  INTEGER NOT NULL REFERENCES modules(id),
    name       TEXT NOT NULL,       -- basename of the path, at registration
    path       TEXT NOT NULL,       -- absolute and canonical (plan D5)
    created_at TEXT NOT NULL,       -- RFC 3339, in UTC
    UNIQUE (module_id, path)
);
INSERT INTO modules (key, name) VALUES ('auto_scrum', 'auto_scrum');
";

/// Migration 2 (NS-32): the tickets of each project, kept only in the database. `key` is the
/// Jira ID or, when none was given, a provisional short UUID (`is_provisional = 1`, so the F4
/// knows which one to replace). Hiding sets `hidden_at`; nothing is ever deleted, except with
/// the project (ON DELETE CASCADE). A hidden ticket still holds its key in the project.
pub const MIGRATION_2: &str = "\
CREATE TABLE tickets (
    id             INTEGER PRIMARY KEY,
    project_id     INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    key            TEXT NOT NULL,     -- the Jira ID, or the provisional short UUID
    is_provisional INTEGER NOT NULL CHECK (is_provisional IN (0, 1)),
    title          TEXT NOT NULL CHECK (trim(title) <> ''),
    created_at     TEXT NOT NULL,     -- RFC 3339, in UTC
    hidden_at      TEXT,              -- RFC 3339, in UTC; NULL while visible
    UNIQUE (project_id, key)
);
";

/// Migration 3 (NS-33): the agents opened from each ticket. `stage` takes the same values as the
/// `$TYPE` of the stages (the names of auto_scrum/templates/); `session_id` is the
/// `claude --session-id`, chosen by the nick (a UUID v4, `Db::random_session_id`). `state` has no
/// CHECK on purpose: the F5 adds states ("stopped", "archived"), and SQLite can't alter a CHECK
/// without rebuilding the table, so the source of the states is the `AgentState` enum (agents.rs),
/// the only writer of the column. The agents go with their ticket (ON DELETE CASCADE), which goes
/// with its project.
pub const MIGRATION_3: &str = "\
CREATE TABLE agents (
    id         INTEGER PRIMARY KEY,
    ticket_id  INTEGER NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    stage      TEXT NOT NULL
               CHECK (stage IN ('po', 'tech_leader', 'development', 'review')),
    session_id TEXT NOT NULL UNIQUE,   -- the claude --session-id, chosen by the nick
    name       TEXT NOT NULL,          -- the claude --name: 'project · Stage · KEY'
    opened_at  TEXT NOT NULL,          -- RFC 3339, in UTC
    state      TEXT NOT NULL           -- 'active' or 'ended' (the F5 adds more)
);
";

/// Migration 4 (NS-34): the settings of the nick, a key and its value. A missing row is the
/// default, which lives only in the code: going back to the default deletes the row, so a
/// future change of the default reaches whoever never changed the setting. The first key is
/// the reserved shortcut (`db::SETTING_RESERVED_SHORTCUT`, in the form of `Shortcut::to_db`).
pub const MIGRATION_4: &str = "\
CREATE TABLE settings (
    key   TEXT PRIMARY KEY,  -- stable identifier in the code: 'reserved_shortcut'
    value TEXT NOT NULL      -- the setting, in the format of its key (keys.rs: Shortcut::to_db)
);
";

/// Migration 5 (NS-36): the current stage of each ticket and the history of its changes. The
/// existing tickets get `po` by the DEFAULT, and a new one is born there too. Unlike
/// `agents.state`, the stage has a CHECK: the five stages are the flow of auto_scrum, not a set
/// the F5 will grow; a new stage comes with a migration that rebuilds the column. The history
/// keeps only the changes (the creation is the `created_at` of the ticket, so a ticket never
/// changed has an empty history, "it started in PO"), without who changed it (a single
/// operator), and goes with its ticket (ON DELETE CASCADE), which goes with its project. Only
/// the operator changes the stage (`tickets::change_stage`); the nick never does it alone.
pub const MIGRATION_5: &str = "\
ALTER TABLE tickets ADD COLUMN stage TEXT NOT NULL DEFAULT 'po'
    CHECK (stage IN ('po', 'tech_leader', 'development', 'review', 'done'));
CREATE TABLE ticket_stage_changes (
    id         INTEGER PRIMARY KEY,
    ticket_id  INTEGER NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    from_stage TEXT NOT NULL
               CHECK (from_stage IN ('po', 'tech_leader', 'development', 'review', 'done')),
    to_stage   TEXT NOT NULL
               CHECK (to_stage IN ('po', 'tech_leader', 'development', 'review', 'done')),
    changed_at TEXT NOT NULL,   -- RFC 3339, in UTC
    CHECK (from_stage <> to_stage)
);
";

/// Migration 6 (NS-39): the agents can be resumed and archived. The states become `active`,
/// `stopped` (the `ended` of before: the claude ended or the nick closed, and the conversation can
/// be resumed) and `archived`; the column still has no CHECK (see the migration 3), and the
/// `AgentState` enum stays the only source of the states in the code (this literal is the
/// exception: a published migration is pinned by a test and never changes). `opened_key` is the
/// ticket key the agent was opened with, so a resume can tell the agent the folder of a ticket
/// whose ID changed; NULL for the agents opened before the NS-39, whose key comes from the end of
/// their name (`agents::opened_key`).
pub const MIGRATION_6: &str = "\
ALTER TABLE agents ADD COLUMN opened_key TEXT;  -- the ticket key at the opening; NULL before NS-39
UPDATE agents SET state = 'stopped' WHERE state = 'ended';
";

/// Migration 7 (NS-40): the optional epics, a level between the project and the ticket that holds
/// long conversations (only of PO and Tech Leader), with no stage. An epic has the key and the
/// title of a ticket, and hiding it (`hidden_at`) hides its whole branch without touching the
/// `hidden_at` of its tickets. A ticket goes into an epic by `tickets.epic_id` (NULL: no epic),
/// which has no ON DELETE: an epic is never deleted alone, only with its project, and then its
/// tickets go too (ON DELETE CASCADE from the project).
///
/// The table `agents` is rebuilt, because SQLite can't alter a NOT NULL, a CHECK nor a foreign
/// key: the owner of an agent is a ticket or an epic, never both and never none, and an agent of
/// an epic is only of PO or Tech Leader (`stages::EPIC_STAGES`). The rebuild works with the
/// foreign keys on, because no table points to `agents`; the `id` of every row is kept (the locks
/// are by `session_id`, but the tree and the tests use the `id`). The column `state` still has no
/// CHECK (see the migration 3): the `AgentState` enum stays its only source.
///
/// The triggers: the key is unique across the tickets and the epics of a project, because both
/// use `.nick/docs/<key>/`, and a UNIQUE does not cross two tables (the code checks it first, with
/// the message in PT-BR; the triggers close the race between two nicks, and their error becomes
/// the same message: `db::is_trigger_abort`). A ticket only goes into an epic of its own project.
pub const MIGRATION_7: &str = "\
CREATE TABLE epics (
    id             INTEGER PRIMARY KEY,
    project_id     INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    key            TEXT NOT NULL,     -- the Jira ID, or the provisional short UUID
    is_provisional INTEGER NOT NULL CHECK (is_provisional IN (0, 1)),
    title          TEXT NOT NULL CHECK (trim(title) <> ''),
    created_at     TEXT NOT NULL,     -- RFC 3339, in UTC
    hidden_at      TEXT,              -- RFC 3339, in UTC; NULL while visible (the whole branch)
    UNIQUE (project_id, key)
);
ALTER TABLE tickets ADD COLUMN epic_id INTEGER REFERENCES epics(id);  -- NULL: no epic
CREATE TABLE agents_new (
    id         INTEGER PRIMARY KEY,
    ticket_id  INTEGER REFERENCES tickets(id) ON DELETE CASCADE,
    epic_id    INTEGER REFERENCES epics(id) ON DELETE CASCADE,
    stage      TEXT NOT NULL
               CHECK (stage IN ('po', 'tech_leader', 'development', 'review')),
    session_id TEXT NOT NULL UNIQUE,
    name       TEXT NOT NULL,
    opened_at  TEXT NOT NULL,
    state      TEXT NOT NULL,          -- no CHECK (NS-33, NS-39): the AgentState enum
    opened_key TEXT,
    CHECK ((ticket_id IS NULL) <> (epic_id IS NULL)),
    CHECK (epic_id IS NULL OR stage IN ('po', 'tech_leader'))
);
INSERT INTO agents_new (id, ticket_id, epic_id, stage, session_id, name, opened_at, state,
                        opened_key)
    SELECT id, ticket_id, NULL, stage, session_id, name, opened_at, state, opened_key FROM agents;
DROP TABLE agents;
ALTER TABLE agents_new RENAME TO agents;
-- the key is unique across the tickets and the epics of a project (both use .nick/docs/<key>/)
CREATE TRIGGER epics_key_not_a_ticket_insert BEFORE INSERT ON epics
    WHEN EXISTS (SELECT 1 FROM tickets WHERE project_id = NEW.project_id AND key = NEW.key)
    BEGIN SELECT RAISE(ABORT, 'nick: key of a ticket'); END;
CREATE TRIGGER epics_key_not_a_ticket_update BEFORE UPDATE OF key ON epics
    WHEN EXISTS (SELECT 1 FROM tickets WHERE project_id = NEW.project_id AND key = NEW.key)
    BEGIN SELECT RAISE(ABORT, 'nick: key of a ticket'); END;
CREATE TRIGGER tickets_key_not_an_epic_insert BEFORE INSERT ON tickets
    WHEN EXISTS (SELECT 1 FROM epics WHERE project_id = NEW.project_id AND key = NEW.key)
    BEGIN SELECT RAISE(ABORT, 'nick: key of an epic'); END;
CREATE TRIGGER tickets_key_not_an_epic_update BEFORE UPDATE OF key ON tickets
    WHEN EXISTS (SELECT 1 FROM epics WHERE project_id = NEW.project_id AND key = NEW.key)
    BEGIN SELECT RAISE(ABORT, 'nick: key of an epic'); END;
-- a ticket only goes to an epic of its own project
CREATE TRIGGER tickets_epic_of_the_project_insert BEFORE INSERT ON tickets
    WHEN NEW.epic_id IS NOT NULL AND NOT EXISTS
         (SELECT 1 FROM epics WHERE id = NEW.epic_id AND project_id = NEW.project_id)
    BEGIN SELECT RAISE(ABORT, 'nick: epic of another project'); END;
CREATE TRIGGER tickets_epic_of_the_project_update BEFORE UPDATE OF epic_id ON tickets
    WHEN NEW.epic_id IS NOT NULL AND NOT EXISTS
         (SELECT 1 FROM epics WHERE id = NEW.epic_id AND project_id = NEW.project_id)
    BEGIN SELECT RAISE(ABORT, 'nick: epic of another project'); END;
";

/// Migration 8 (NS-50): the session a stopped agent is resumed by. claude may go on with a
/// conversation in another session (a `continued-in` record in the file of the old one, followed by
/// `launcher::has_conversation`); the resume then stores that session here. `session_id`
/// never changes: it is the `--session-id` of the opening, its UNIQUE and the key of the lock. The
/// effective session of an agent is `resume_session_id`, or `session_id` when NULL (every row of
/// before). The UNIQUE index keeps two agents from resuming the same conversation; in SQLite many
/// NULLs don't break it.
pub const MIGRATION_8: &str = "\
ALTER TABLE agents ADD COLUMN resume_session_id TEXT;  -- the session of the resume; NULL: session_id
CREATE UNIQUE INDEX agents_resume_session_id ON agents(resume_session_id);
";

/// Migration 9 (NS-45): the stage "Aberto" (`open`), before PO, and the source of each change of
/// the stage. A new ticket is born in `open` by the DEFAULT (the `insert_ticket` did not change),
/// and the existing ones keep the stage they have. The history gains `source`: `operator` (the
/// dialog, `tickets::change_stage`) or `agent_opening` (opening a new agent of a later stage moves
/// the ticket to it, `tickets::advance_on_agent_opening`). The rule of the migration 5, "the nick
/// never changes the stage alone", is replaced by this one (the migration 5 is pinned and keeps
/// its comment). `source` has no DEFAULT, so every INSERT says it; the rows of before become
/// `operator`, because until the NS-45 only the operator changed the stage.
///
/// SQLite can't alter a CHECK, so both tables are rebuilt (CREATE `x_new`, INSERT ... SELECT with
/// the `id`, DROP, RENAME, as the `agents` of the migration 7), with the columns in the same
/// order. Unlike the migration 7, other tables point to `tickets` (`agents.ticket_id` and the
/// history, with ON DELETE CASCADE): with the foreign keys on, the DROP would delete all their
/// rows. So every migration runs with the foreign keys off and a `foreign_key_check` before the
/// commit (`Db::open_with`); keeping the `id`s keeps every link valid, and the check proves it. The
/// six triggers of the migration 7 (four on `tickets`, two on `epics` that read `tickets`) would
/// go with the table, and the RENAME checks the whole schema: they are dropped first and created
/// again after, with the same text as in the migration 7.
pub const MIGRATION_9: &str = "\
DROP TRIGGER epics_key_not_a_ticket_insert;
DROP TRIGGER epics_key_not_a_ticket_update;
DROP TRIGGER tickets_key_not_an_epic_insert;
DROP TRIGGER tickets_key_not_an_epic_update;
DROP TRIGGER tickets_epic_of_the_project_insert;
DROP TRIGGER tickets_epic_of_the_project_update;
CREATE TABLE tickets_new (
    id             INTEGER PRIMARY KEY,
    project_id     INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    key            TEXT NOT NULL,     -- the Jira ID, or the provisional short UUID
    is_provisional INTEGER NOT NULL CHECK (is_provisional IN (0, 1)),
    title          TEXT NOT NULL CHECK (trim(title) <> ''),
    created_at     TEXT NOT NULL,     -- RFC 3339, in UTC
    hidden_at      TEXT,              -- RFC 3339, in UTC; NULL while visible
    stage          TEXT NOT NULL DEFAULT 'open'
                   CHECK (stage IN ('open', 'po', 'tech_leader', 'development', 'review', 'done')),
    epic_id        INTEGER REFERENCES epics(id),  -- NULL: no epic
    UNIQUE (project_id, key)
);
INSERT INTO tickets_new (id, project_id, key, is_provisional, title, created_at, hidden_at,
                         stage, epic_id)
    SELECT id, project_id, key, is_provisional, title, created_at, hidden_at, stage, epic_id
    FROM tickets;
CREATE TABLE ticket_stage_changes_new (
    id         INTEGER PRIMARY KEY,
    ticket_id  INTEGER NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    from_stage TEXT NOT NULL
               CHECK (from_stage IN ('open', 'po', 'tech_leader', 'development', 'review', 'done')),
    to_stage   TEXT NOT NULL
               CHECK (to_stage IN ('open', 'po', 'tech_leader', 'development', 'review', 'done')),
    source     TEXT NOT NULL CHECK (source IN ('operator', 'agent_opening')),
    changed_at TEXT NOT NULL,   -- RFC 3339, in UTC
    CHECK (from_stage <> to_stage)
);
INSERT INTO ticket_stage_changes_new (id, ticket_id, from_stage, to_stage, source, changed_at)
    SELECT id, ticket_id, from_stage, to_stage, 'operator', changed_at FROM ticket_stage_changes;
DROP TABLE ticket_stage_changes;
DROP TABLE tickets;
ALTER TABLE tickets_new RENAME TO tickets;
ALTER TABLE ticket_stage_changes_new RENAME TO ticket_stage_changes;
-- the key is unique across the tickets and the epics of a project (both use .nick/docs/<key>/)
CREATE TRIGGER epics_key_not_a_ticket_insert BEFORE INSERT ON epics
    WHEN EXISTS (SELECT 1 FROM tickets WHERE project_id = NEW.project_id AND key = NEW.key)
    BEGIN SELECT RAISE(ABORT, 'nick: key of a ticket'); END;
CREATE TRIGGER epics_key_not_a_ticket_update BEFORE UPDATE OF key ON epics
    WHEN EXISTS (SELECT 1 FROM tickets WHERE project_id = NEW.project_id AND key = NEW.key)
    BEGIN SELECT RAISE(ABORT, 'nick: key of a ticket'); END;
CREATE TRIGGER tickets_key_not_an_epic_insert BEFORE INSERT ON tickets
    WHEN EXISTS (SELECT 1 FROM epics WHERE project_id = NEW.project_id AND key = NEW.key)
    BEGIN SELECT RAISE(ABORT, 'nick: key of an epic'); END;
CREATE TRIGGER tickets_key_not_an_epic_update BEFORE UPDATE OF key ON tickets
    WHEN EXISTS (SELECT 1 FROM epics WHERE project_id = NEW.project_id AND key = NEW.key)
    BEGIN SELECT RAISE(ABORT, 'nick: key of an epic'); END;
-- a ticket only goes to an epic of its own project
CREATE TRIGGER tickets_epic_of_the_project_insert BEFORE INSERT ON tickets
    WHEN NEW.epic_id IS NOT NULL AND NOT EXISTS
         (SELECT 1 FROM epics WHERE id = NEW.epic_id AND project_id = NEW.project_id)
    BEGIN SELECT RAISE(ABORT, 'nick: epic of another project'); END;
CREATE TRIGGER tickets_epic_of_the_project_update BEFORE UPDATE OF epic_id ON tickets
    WHEN NEW.epic_id IS NOT NULL AND NOT EXISTS
         (SELECT 1 FROM epics WHERE id = NEW.epic_id AND project_id = NEW.project_id)
    BEGIN SELECT RAISE(ABORT, 'nick: epic of another project'); END;
";

/// Migration 10 (NS-54): the state of an epic, open or done. `done_at` is when it was done, in the
/// format of `hidden_at` (RFC 3339, in UTC); NULL while it is open. The rule, always: a done epic
/// has every ticket done. It lives in the code, not here: `Db::complete_epic` only completes an
/// epic with tickets and all of them done (one conditioned UPDATE), and the only three writers of
/// a ticket that could break it (`Db::insert_ticket_reopening`, `set_ticket_epic` and
/// `change_ticket_stage`) open the epic again in the same transaction, so the status bar can say
/// so (a trigger would do it silently). No CHECK: it is a timestamp, as `hidden_at`, and two
/// states need no enum in the database; so the table is not rebuilt. Every epic of before stays
/// open, even one whose tickets are all done: the operator completes it when they want.
pub const MIGRATION_10: &str = "\
ALTER TABLE epics ADD COLUMN done_at TEXT;  -- RFC 3339, in UTC; NULL while open (NS-54)
";

/// Migration 11 (NS-61): the stage "Rejeitado" (`rejected`), for a ticket that will not be done,
/// and the reason of the rejection in the history. `rejected` goes into the CHECK of the stage of
/// both tables (the DEFAULT stays `open`); the history gains `reason`, required in a change to
/// `rejected` and absent in every other one (one CHECK ties them), trimmed by the code and not
/// empty nor longer than 120 characters here (`length` counts the characters of a TEXT, as
/// `chars().count()` in Rust). The rows of before get `reason = NULL`: none of them is a
/// rejection. The stage of the agents (`agents.stage`) does not change: there is no agent of
/// Rejeitado. Published migrations are never edited, so the migrations 5 and 9 keep their text
/// and their comments.
///
/// The rebuild is the one of the migration 9, with its three traps repeated: the foreign keys off
/// around the loop and a `foreign_key_check` before the commit (`Db::open_with`, unchanged), so
/// the DROP of `tickets` deletes no child; the six triggers of the migration 7 dropped first and
/// created again after the RENAME with the same text as in the migration 9; and the `id` of every
/// row kept, with the columns of `tickets` in the same order (`TICKET_COLUMNS` did not change).
/// The `sqlite_master` of a version 10 database has nothing else that reads these tables but
/// the autoindex of `UNIQUE (project_id, key)`, which the new table makes again.
pub const MIGRATION_11: &str = "\
DROP TRIGGER epics_key_not_a_ticket_insert;
DROP TRIGGER epics_key_not_a_ticket_update;
DROP TRIGGER tickets_key_not_an_epic_insert;
DROP TRIGGER tickets_key_not_an_epic_update;
DROP TRIGGER tickets_epic_of_the_project_insert;
DROP TRIGGER tickets_epic_of_the_project_update;
CREATE TABLE tickets_new (
    id             INTEGER PRIMARY KEY,
    project_id     INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    key            TEXT NOT NULL,     -- the Jira ID, or the provisional short UUID
    is_provisional INTEGER NOT NULL CHECK (is_provisional IN (0, 1)),
    title          TEXT NOT NULL CHECK (trim(title) <> ''),
    created_at     TEXT NOT NULL,     -- RFC 3339, in UTC
    hidden_at      TEXT,              -- RFC 3339, in UTC; NULL while visible
    stage          TEXT NOT NULL DEFAULT 'open'
                   CHECK (stage IN ('open', 'po', 'tech_leader', 'development', 'review', 'done',
                                    'rejected')),
    epic_id        INTEGER REFERENCES epics(id),  -- NULL: no epic
    UNIQUE (project_id, key)
);
INSERT INTO tickets_new (id, project_id, key, is_provisional, title, created_at, hidden_at,
                         stage, epic_id)
    SELECT id, project_id, key, is_provisional, title, created_at, hidden_at, stage, epic_id
    FROM tickets;
CREATE TABLE ticket_stage_changes_new (
    id         INTEGER PRIMARY KEY,
    ticket_id  INTEGER NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    from_stage TEXT NOT NULL
               CHECK (from_stage IN ('open', 'po', 'tech_leader', 'development', 'review', 'done',
                                     'rejected')),
    to_stage   TEXT NOT NULL
               CHECK (to_stage IN ('open', 'po', 'tech_leader', 'development', 'review', 'done',
                                   'rejected')),
    source     TEXT NOT NULL CHECK (source IN ('operator', 'agent_opening')),
    reason     TEXT,            -- why it was rejected; only in a change to 'rejected'
    changed_at TEXT NOT NULL,   -- RFC 3339, in UTC
    CHECK (from_stage <> to_stage),
    CHECK ((to_stage = 'rejected') = (reason IS NOT NULL)),
    CHECK (reason IS NULL OR (trim(reason) <> '' AND length(reason) <= 120))
);
INSERT INTO ticket_stage_changes_new (id, ticket_id, from_stage, to_stage, source, reason,
                                      changed_at)
    SELECT id, ticket_id, from_stage, to_stage, source, NULL, changed_at
    FROM ticket_stage_changes;
DROP TABLE ticket_stage_changes;
DROP TABLE tickets;
ALTER TABLE tickets_new RENAME TO tickets;
ALTER TABLE ticket_stage_changes_new RENAME TO ticket_stage_changes;
-- the key is unique across the tickets and the epics of a project (both use .nick/docs/<key>/)
CREATE TRIGGER epics_key_not_a_ticket_insert BEFORE INSERT ON epics
    WHEN EXISTS (SELECT 1 FROM tickets WHERE project_id = NEW.project_id AND key = NEW.key)
    BEGIN SELECT RAISE(ABORT, 'nick: key of a ticket'); END;
CREATE TRIGGER epics_key_not_a_ticket_update BEFORE UPDATE OF key ON epics
    WHEN EXISTS (SELECT 1 FROM tickets WHERE project_id = NEW.project_id AND key = NEW.key)
    BEGIN SELECT RAISE(ABORT, 'nick: key of a ticket'); END;
CREATE TRIGGER tickets_key_not_an_epic_insert BEFORE INSERT ON tickets
    WHEN EXISTS (SELECT 1 FROM epics WHERE project_id = NEW.project_id AND key = NEW.key)
    BEGIN SELECT RAISE(ABORT, 'nick: key of an epic'); END;
CREATE TRIGGER tickets_key_not_an_epic_update BEFORE UPDATE OF key ON tickets
    WHEN EXISTS (SELECT 1 FROM epics WHERE project_id = NEW.project_id AND key = NEW.key)
    BEGIN SELECT RAISE(ABORT, 'nick: key of an epic'); END;
-- a ticket only goes to an epic of its own project
CREATE TRIGGER tickets_epic_of_the_project_insert BEFORE INSERT ON tickets
    WHEN NEW.epic_id IS NOT NULL AND NOT EXISTS
         (SELECT 1 FROM epics WHERE id = NEW.epic_id AND project_id = NEW.project_id)
    BEGIN SELECT RAISE(ABORT, 'nick: epic of another project'); END;
CREATE TRIGGER tickets_epic_of_the_project_update BEFORE UPDATE OF epic_id ON tickets
    WHEN NEW.epic_id IS NOT NULL AND NOT EXISTS
         (SELECT 1 FROM epics WHERE id = NEW.epic_id AND project_id = NEW.project_id)
    BEGIN SELECT RAISE(ABORT, 'nick: epic of another project'); END;
";

/// Migration 12 (NS-70): the engine of each agent, the program that runs its conversation
/// (`claude` or `codex`). The agents of before get `claude` by the DEFAULT: every one of them was
/// opened in claude. Unlike `agents.state`, and like `agents.stage`, the engine has a CHECK: a
/// new engine is a decision of an epic (the code of the engine, its rules, its notices), not a
/// set that grows from the code alone, so it comes with a migration of its own that rebuilds the
/// column. The source of the values is the `Engine` enum (agents.rs). An `ADD COLUMN` with a
/// CHECK and a DEFAULT does not rebuild the table, so no trigger is touched.
pub const MIGRATION_12: &str = "\
ALTER TABLE agents ADD COLUMN engine TEXT NOT NULL DEFAULT 'claude'
    CHECK (engine IN ('claude', 'codex'));  -- NS-70: the engine of the agent
";

/// NS-71: compare the suggestion with the choice to calibrate the scale and threshold.
/// NULL means an agent without a suggestion (non-development or opened before NS-71).
pub const MIGRATION_13: &str = "\
ALTER TABLE agents ADD COLUMN suggested_engine TEXT
    CHECK (suggested_engine IS NULL OR suggested_engine IN ('claude', 'codex'));
ALTER TABLE agents ADD COLUMN complexity_score INTEGER
    CHECK (complexity_score IS NULL OR complexity_score BETWEEN 0 AND 10);
ALTER TABLE agents ADD COLUMN complexity_status TEXT
    CHECK (complexity_status IS NULL OR complexity_status IN ('scored', 'missing', 'invalid', 'no_plan'));
";

/// NS-85: the effective jail of the last run of a Codex agent.
pub const MIGRATION_14: &str = "\
ALTER TABLE agents ADD COLUMN last_jail INTEGER
    CHECK (last_jail IS NULL OR last_jail IN (0, 1));  -- NS-85: the jail of the last run of a Codex agent
";

/// NS-90. Future rebuilds of agents, tickets or epics must also recreate these triggers.
pub const MIGRATION_15: &str = "\
CREATE TABLE usage_agents (
    id INTEGER PRIMARY KEY,
    agent_id INTEGER REFERENCES agents(id) ON DELETE SET NULL,
    ticket_id INTEGER REFERENCES tickets(id) ON DELETE SET NULL,
    epic_id INTEGER REFERENCES epics(id) ON DELETE SET NULL,
    session_id TEXT NOT NULL UNIQUE, resume_session_id TEXT,
    engine TEXT NOT NULL, stage TEXT NOT NULL, project_name TEXT NOT NULL,
    project_path TEXT NOT NULL, owner_type TEXT NOT NULL, owner_key TEXT NOT NULL,
    name TEXT NOT NULL, opened_at TEXT NOT NULL
);
INSERT INTO usage_agents(agent_id,ticket_id,epic_id,session_id,resume_session_id,engine,stage,project_name,project_path,owner_type,owner_key,name,opened_at)
SELECT a.id,a.ticket_id,a.epic_id,a.session_id,a.resume_session_id,a.engine,a.stage,
       p.name,p.path,CASE WHEN a.ticket_id IS NULL THEN 'epic' ELSE 'ticket' END,
       coalesce(t.key,e.key),a.name,a.opened_at
FROM agents a LEFT JOIN tickets t ON t.id=a.ticket_id LEFT JOIN epics e ON e.id=a.epic_id
JOIN projects p ON p.id=coalesce(t.project_id,e.project_id);
CREATE TRIGGER usage_open AFTER INSERT ON agents BEGIN
    INSERT INTO usage_agents(agent_id,ticket_id,epic_id,session_id,resume_session_id,engine,stage,project_name,project_path,owner_type,owner_key,name,opened_at)
    SELECT a.id,a.ticket_id,a.epic_id,a.session_id,a.resume_session_id,a.engine,a.stage,
           p.name,p.path,CASE WHEN a.ticket_id IS NULL THEN 'epic' ELSE 'ticket' END,
           coalesce(t.key,e.key),a.name,a.opened_at
    FROM agents a LEFT JOIN tickets t ON t.id=a.ticket_id LEFT JOIN epics e ON e.id=a.epic_id
    JOIN projects p ON p.id=coalesce(t.project_id,e.project_id)
    WHERE a.id=NEW.id
    ON CONFLICT(session_id) DO UPDATE SET
        agent_id=excluded.agent_id,
        ticket_id=excluded.ticket_id,
        epic_id=excluded.epic_id,
        resume_session_id=excluded.resume_session_id,
        engine=excluded.engine,
        stage=excluded.stage,
        project_name=excluded.project_name,
        project_path=excluded.project_path,
        owner_type=excluded.owner_type,
        owner_key=excluded.owner_key,
        name=excluded.name,
        opened_at=excluded.opened_at;
END;
CREATE TRIGGER usage_resume AFTER UPDATE OF resume_session_id ON agents BEGIN
    UPDATE usage_agents SET resume_session_id=NEW.resume_session_id WHERE agent_id=NEW.id;
END;
CREATE TRIGGER usage_ticket AFTER UPDATE OF key ON tickets BEGIN
    UPDATE usage_agents SET owner_key=NEW.key WHERE ticket_id=NEW.id;
    UPDATE usage_sessions SET owner_key=NEW.key
    WHERE usage_agent_id IS NULL AND owner_key=OLD.key
      AND project_path=(SELECT path FROM projects WHERE id=OLD.project_id);
END;
CREATE TRIGGER usage_epic AFTER UPDATE OF key ON epics BEGIN
    UPDATE usage_agents SET owner_key=NEW.key WHERE epic_id=NEW.id;
    UPDATE usage_sessions SET owner_key=NEW.key
    WHERE usage_agent_id IS NULL AND owner_key=OLD.key
      AND project_path=(SELECT path FROM projects WHERE id=OLD.project_id);
END;
CREATE TABLE usage_sessions (
    id INTEGER PRIMARY KEY, engine TEXT NOT NULL, session_id TEXT NOT NULL,
    usage_agent_id INTEGER REFERENCES usage_agents(id), project_name TEXT NOT NULL,
    project_path TEXT NOT NULL, owner_key TEXT, stage TEXT,
    attribution TEXT NOT NULL CHECK(attribution IN ('agent','name','none')),
    status TEXT NOT NULL CHECK(status IN ('ok','partial','unreadable')),
    next_session_id TEXT, file_size INTEGER, file_mtime INTEGER, reader_version INTEGER NOT NULL,
    read_at TEXT NOT NULL, UNIQUE(engine,session_id)
);
CREATE TABLE usage_calls (
    id INTEGER PRIMARY KEY, usage_session_id INTEGER NOT NULL REFERENCES usage_sessions(id),
    engine TEXT NOT NULL, call_key TEXT NOT NULL, at TEXT NOT NULL, model TEXT,
    input_new INTEGER, cache_write INTEGER, cache_read INTEGER, output INTEGER,
    context INTEGER, subagent INTEGER NOT NULL, UNIQUE(engine,call_key)
);
CREATE INDEX usage_by_session ON usage_calls(usage_session_id);
CREATE INDEX usage_by_time ON usage_calls(at);
CREATE TABLE usage_quotas (
    engine TEXT NOT NULL, window_minutes INTEGER NOT NULL, used_percent REAL NOT NULL,
    resets_at INTEGER NOT NULL, sampled_at TEXT NOT NULL,
    UNIQUE(engine,window_minutes,resets_at,used_percent)
);
";

pub const MIGRATION_16: &str = "CREATE TABLE usage_turns (
    usage_session_id INTEGER NOT NULL REFERENCES usage_sessions(id),
    at TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('prompt','message','interrupt')),
    UNIQUE(usage_session_id,at,kind)
);
CREATE TABLE review_rounds (
    usage_session_id INTEGER NOT NULL REFERENCES usage_sessions(id),
    turn_at TEXT NOT NULL, result TEXT CHECK(result IN ('approved','rejected')),
    high INTEGER, medium INTEGER, low INTEGER,
    status TEXT NOT NULL CHECK(status IN ('ok','unreadable')),
    file_mtime INTEGER NOT NULL, recorded_at TEXT NOT NULL,
    UNIQUE(usage_session_id,turn_at)
);
";

pub const MIGRATION_17: &str = "CREATE TABLE variants (
    id INTEGER PRIMARY KEY,
    project_path TEXT NOT NULL, name TEXT NOT NULL,
    engine TEXT NOT NULL CHECK (engine IN ('claude','codex')),
    model TEXT, effort TEXT, fingerprint TEXT NOT NULL,
    stages TEXT NOT NULL,            -- como no variant.conf
    templates TEXT NOT NULL,         -- JSON {tipo: texto do template}; o texto do prompt, nunca de conversa
    first_used_at TEXT NOT NULL,
    UNIQUE (project_path, name, fingerprint)
);
ALTER TABLE agents ADD COLUMN variant_id INTEGER REFERENCES variants(id);         -- o que rodou; NULL = padrão
ALTER TABLE agents ADD COLUMN drawn_variant_id INTEGER REFERENCES variants(id);   -- o sorteado; NULL = padrão
ALTER TABLE agents ADD COLUMN draw TEXT CHECK (draw IS NULL OR draw IN ('accepted','refused'));
-- draw NULL: sem sorteio (antes do NS-91, sem variante em teste, ou vínculo)
ALTER TABLE usage_agents ADD COLUMN variant_id INTEGER REFERENCES variants(id);
ALTER TABLE usage_agents ADD COLUMN drawn_variant_id INTEGER REFERENCES variants(id);
ALTER TABLE usage_agents ADD COLUMN draw TEXT;
DROP TRIGGER usage_open;
CREATE TRIGGER usage_open AFTER INSERT ON agents BEGIN
    INSERT INTO usage_agents(agent_id,ticket_id,epic_id,session_id,resume_session_id,engine,stage,project_name,project_path,owner_type,owner_key,name,opened_at,variant_id,drawn_variant_id,draw)
    SELECT a.id,a.ticket_id,a.epic_id,a.session_id,a.resume_session_id,a.engine,a.stage,
           p.name,p.path,CASE WHEN a.ticket_id IS NULL THEN 'epic' ELSE 'ticket' END,
           coalesce(t.key,e.key),a.name,a.opened_at,a.variant_id,a.drawn_variant_id,a.draw
    FROM agents a LEFT JOIN tickets t ON t.id=a.ticket_id LEFT JOIN epics e ON e.id=a.epic_id
    JOIN projects p ON p.id=coalesce(t.project_id,e.project_id)
    WHERE a.id=NEW.id
    ON CONFLICT(session_id) DO UPDATE SET
        agent_id=excluded.agent_id,
        ticket_id=excluded.ticket_id,
        epic_id=excluded.epic_id,
        resume_session_id=excluded.resume_session_id,
        engine=excluded.engine,
        stage=excluded.stage,
        project_name=excluded.project_name,
        project_path=excluded.project_path,
        owner_type=excluded.owner_type,
        owner_key=excluded.owner_key,
        name=excluded.name,
        opened_at=excluded.opened_at,
        variant_id=excluded.variant_id,
        drawn_variant_id=excluded.drawn_variant_id,
        draw=excluded.draw;
END;
";

/// Migration 18 (NS-105): the rounds and the runs of the controlled repetition. Not consumption
/// of the project nor of a ticket (no row of `usage_sessions`), and with no link to the agents nor
/// the projects: removing them keeps the rounds.
pub const MIGRATION_18: &str = "CREATE TABLE repetition_rounds (
    id INTEGER PRIMARY KEY,
    project_path TEXT NOT NULL, case_name TEXT NOT NULL, case_fingerprint TEXT NOT NULL,
    type TEXT NOT NULL CHECK (type IN ('po','tech_leader','review')),
    engine TEXT NOT NULL CHECK (engine IN ('claude','codex')),
    state_sha TEXT NOT NULL, base_sha TEXT NOT NULL,
    estimate_pp REAL,               -- NULL: sem estimativa
    run_limit INTEGER,              -- NULL: sem limite do operador
    started_at TEXT NOT NULL, finished_at TEXT,
    status TEXT NOT NULL CHECK (status IN ('running','done','stopped','failed'))
);
CREATE TABLE repetition_runs (
    id INTEGER PRIMARY KEY,
    round_id INTEGER NOT NULL REFERENCES repetition_rounds(id),
    variant_id INTEGER REFERENCES variants(id),   -- NULL: padrão
    repetition INTEGER NOT NULL,                  -- 1..REPETITIONS
    session_id TEXT, prompt_fingerprint TEXT NOT NULL, output_dir TEXT NOT NULL,
    started_at TEXT NOT NULL, finished_at TEXT,
    result TEXT CHECK (result IS NULL OR result IN ('ok','failed','timeout','stopped')),
    reason TEXT,
    input INTEGER, cache INTEGER, output INTEGER, peak INTEGER, calls INTEGER,
    tokens INTEGER, partial INTEGER NOT NULL DEFAULT 0,
    quota_before REAL, quota_after REAL, quota_resets_at INTEGER, quota_used REAL
);
CREATE INDEX repetition_runs_by_round ON repetition_runs(round_id);
";

/// NS-105 (review): the last round of a case (`Db::repetition_last_round`, one per case in the
/// listing) is found by its project and its name, not by a scan of every round. A migration of
/// its own, because databases already at version 18 exist.
pub const MIGRATION_19: &str = "CREATE INDEX repetition_rounds_by_case \
    ON repetition_rounds(project_path, case_name, id);
";

/// NS-107, D1: directed grants local to this machine, removed with either project.
pub const MIGRATION_20: &str = "CREATE TABLE project_reads (
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    read_project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    PRIMARY KEY (project_id, read_project_id),
    CHECK (project_id <> read_project_id)
);";

/// NS-106: blind evaluations, judgments and decisions.
pub const MIGRATION_21: &str = "CREATE TABLE repetition_judges (
    id INTEGER PRIMARY KEY, project_path TEXT NOT NULL, fingerprint TEXT NOT NULL,
    engine TEXT NOT NULL CHECK (engine IN ('claude','codex')), model TEXT NOT NULL,
    effort TEXT NOT NULL, template TEXT NOT NULL,
    UNIQUE (project_path, fingerprint));
ALTER TABLE repetition_rounds ADD COLUMN judge_id INTEGER REFERENCES repetition_judges(id); -- NULL: sem juiz
ALTER TABLE repetition_rounds ADD COLUMN criteria TEXT;  -- JSON dos itens de critério no início da rodada
ALTER TABLE repetition_rounds ADD COLUMN defects TEXT;   -- JSON dos defeitos conhecidos (Review)
ALTER TABLE repetition_runs ADD COLUMN blind_label TEXT;
CREATE UNIQUE INDEX repetition_runs_label ON repetition_runs(round_id, blind_label)
    WHERE blind_label IS NOT NULL;
CREATE TABLE repetition_judgments (
    id INTEGER PRIMARY KEY, run_id INTEGER NOT NULL UNIQUE REFERENCES repetition_runs(id),
    judge_id INTEGER NOT NULL REFERENCES repetition_judges(id),
    session_id TEXT, output_dir TEXT NOT NULL, started_at TEXT NOT NULL, finished_at TEXT,
    result TEXT CHECK (result IS NULL OR result IN ('ok','failed','timeout','stopped')), reason TEXT,
    input INTEGER, cache INTEGER, output INTEGER, peak INTEGER, calls INTEGER, tokens INTEGER,
    partial INTEGER NOT NULL DEFAULT 0,
    quota_before REAL, quota_after REAL, quota_resets_at INTEGER, quota_used REAL);
CREATE TABLE repetition_marks (
    run_id INTEGER NOT NULL REFERENCES repetition_runs(id),
    source TEXT NOT NULL CHECK (source IN ('judge','analyst')),
    item TEXT NOT NULL CHECK (item IN ('criterion','finding')), number INTEGER NOT NULL,
    mark TEXT NOT NULL CHECK (mark IN ('met','unmet','known','unmatched','false_alarm','real_unlisted')),
    defect INTEGER,           -- 'known': o número do defeito
    reason TEXT,              -- o motivo do juiz
    PRIMARY KEY (run_id, source, item, number));
CREATE TABLE repetition_evaluations (
    run_id INTEGER NOT NULL REFERENCES repetition_runs(id),
    source TEXT NOT NULL CHECK (source IN ('judge','analyst')),
    finished_at TEXT NOT NULL, note TEXT, findings INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (run_id, source));
CREATE TABLE repetition_decisions (
    id INTEGER PRIMARY KEY, project_path TEXT NOT NULL, case_name TEXT NOT NULL,
    case_fingerprint TEXT NOT NULL, engine TEXT NOT NULL, judge_fingerprint TEXT,  -- NULL: sem juiz
    variant_id INTEGER REFERENCES variants(id),
    decision TEXT NOT NULL CHECK (decision IN ('adopt','reject','more')),
    suggestion TEXT NOT NULL CHECK (suggestion IN ('adopt','reject','more')),
    reason TEXT NOT NULL, note TEXT, runs_variant INTEGER NOT NULL, runs_default INTEGER NOT NULL,
    decided_at TEXT NOT NULL);
";

/// NS-92: the tickets of migration of the instructions of a project (marked by the dialog
/// "Instruções do projeto"), with the measure of their files when created and when a Done passed
/// the check.
pub const MIGRATION_22: &str = "CREATE TABLE instruction_cleanups (
    ticket_id   INTEGER PRIMARY KEY REFERENCES tickets(id) ON DELETE CASCADE,
    project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    created_at  TEXT NOT NULL,
    before      TEXT NOT NULL,      -- Snapshot do \"antes\" (JSON: arquivo -> bytes, id)
    finished_at TEXT,               -- NULL até um Feito com conferência aprovada
    after       TEXT                -- Snapshot do \"depois\", junto com finished_at
);";

/// NS-94: the kind of a ticket of the instructions (a migration of the NS-92, or a cleanup),
/// the only thing that says which brief goes in its form (the title is editable), and the text
/// of the check of the instructions when it was created and when its Done passed.
pub const MIGRATION_23: &str =
    "ALTER TABLE instruction_cleanups ADD COLUMN kind TEXT NOT NULL DEFAULT 'migration' \
CHECK (kind IN ('migration', 'cleanup'));
ALTER TABLE instruction_cleanups ADD COLUMN before_check TEXT;
ALTER TABLE instruction_cleanups ADD COLUMN after_check TEXT;";

/// NS-96: the runs of the suite before a Review, the result of each command and what each Review
/// agent received. The lists of the CHECKs are the `key()` of the enums of `checks.rs`.
pub const MIGRATION_24: &str = "\
CREATE TABLE check_runs (
    id INTEGER PRIMARY KEY,
    ticket_id INTEGER NOT NULL REFERENCES tickets(id) ON DELETE CASCADE,
    agent_id INTEGER REFERENCES agents(id) ON DELETE SET NULL,
    purpose TEXT NOT NULL CHECK (purpose IN ('opening','round','standalone')),
    started_at TEXT NOT NULL,
    finished_at TEXT,
    duration_ms INTEGER,
    head TEXT,
    branch TEXT,
    tree TEXT,                -- NULL: the version of the code is not known
    dirty INTEGER CHECK (dirty IN (0, 1)),
    outcome TEXT NOT NULL CHECK (outcome IN ('running','passed','failed','timed_out','cancelled','error')),
    decision TEXT CHECK (decision IN ('review','development')),  -- NULL: the result still waits
    stale_at TEXT,
    error TEXT
);
CREATE INDEX check_runs_ticket ON check_runs(ticket_id, id);
CREATE INDEX check_runs_agent ON check_runs(agent_id);
CREATE TABLE check_results (
    run_id INTEGER NOT NULL REFERENCES check_runs(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    command TEXT NOT NULL,
    outcome TEXT NOT NULL CHECK (outcome IN ('passed','failed','timed_out','cancelled','not_started','not_run')),
    exit_code INTEGER,
    duration_ms INTEGER,
    output_path TEXT,
    truncated INTEGER NOT NULL DEFAULT 0 CHECK (truncated IN (0, 1)),
    PRIMARY KEY (run_id, position)
);
CREATE TABLE check_deliveries (
    id INTEGER PRIMARY KEY,
    usage_agent_id INTEGER NOT NULL REFERENCES usage_agents(id) ON DELETE CASCADE,
    run_id INTEGER REFERENCES check_runs(id) ON DELETE SET NULL,
    kind TEXT NOT NULL CHECK (kind IN ('opening','round')),
    run_outcome TEXT NOT NULL,
    delivered_at TEXT NOT NULL
);
CREATE INDEX check_deliveries_agent ON check_deliveries(usage_agent_id);
CREATE INDEX check_deliveries_run ON check_deliveries(run_id);
";

/// NS-109: the virtualenv a run used, the runs the operator handed to the agent and what each
/// Review agent was asked (to run the suite). The `decision` of a run handed over stays 'review':
/// `by_agent_at` tells it. The lists of the CHECKs are the `key()` of the enums of `checks.rs`.
pub const MIGRATION_25: &str = "\
ALTER TABLE check_runs ADD COLUMN venv TEXT CHECK (venv IN ('.venv','venv'));
ALTER TABLE check_runs ADD COLUMN by_agent_at TEXT;  -- the operator handed the suite to the agent
CREATE TABLE check_requests (       -- a Review was asked to run the suite
    id INTEGER PRIMARY KEY,
    usage_agent_id INTEGER NOT NULL REFERENCES usage_agents(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('opening','round')),
    requested_at TEXT NOT NULL
);
CREATE INDEX check_requests_agent ON check_requests(usage_agent_id);
";

/// NS-108: what each Development agent received back, a failed suite, a rejected round or both.
/// `has_checks` stays when the run is deleted; `review_at` (the `gravada_em` of the round) is what
/// identifies the round, whose number repeats when the `review.md` is written anew. The list of
/// the CHECK of `kind` is the `key()` of `giveback::Delivery`.
pub const MIGRATION_26: &str = "\
CREATE TABLE development_deliveries (
    id INTEGER PRIMARY KEY,
    usage_agent_id INTEGER NOT NULL REFERENCES usage_agents(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('opening','pasted','resumed')),
    has_checks INTEGER NOT NULL CHECK (has_checks IN (0, 1)),
    run_id INTEGER REFERENCES check_runs(id) ON DELETE SET NULL,
    review_round INTEGER,
    review_at TEXT,
    context INTEGER,          -- tokens of the agent then; NULL: no data, or a new agent
    delivered_at TEXT NOT NULL,
    CHECK ((review_round IS NULL) = (review_at IS NULL)),
    CHECK (has_checks = 1 OR review_at IS NOT NULL)
);
CREATE INDEX development_deliveries_agent ON development_deliveries(usage_agent_id);
CREATE INDEX development_deliveries_run ON development_deliveries(run_id);
";

pub const MIGRATION_27: &str = "
ALTER TABLE usage_agents ADD COLUMN run_model TEXT;
ALTER TABLE usage_agents ADD COLUMN run_effort TEXT;
ALTER TABLE review_rounds ADD COLUMN escaped INTEGER CHECK(escaped>=0);
ALTER TABLE review_rounds ADD COLUMN introduced INTEGER CHECK(introduced>=0);
";

/// Every migration, in order. The schema version of a fully migrated database is its length.
pub const MIGRATIONS: &[&str] = &[
    MIGRATION_1,
    MIGRATION_2,
    MIGRATION_3,
    MIGRATION_4,
    MIGRATION_5,
    MIGRATION_6,
    MIGRATION_7,
    MIGRATION_8,
    MIGRATION_9,
    MIGRATION_10,
    MIGRATION_11,
    MIGRATION_12,
    MIGRATION_13,
    MIGRATION_14,
    MIGRATION_15,
    MIGRATION_16,
    MIGRATION_17,
    MIGRATION_18,
    MIGRATION_19,
    MIGRATION_20,
    MIGRATION_21,
    MIGRATION_22,
    MIGRATION_23,
    MIGRATION_24,
    MIGRATION_25,
    MIGRATION_26,
    MIGRATION_27,
];
