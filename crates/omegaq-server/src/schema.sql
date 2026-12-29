-- The server's own database, version 4. The projects are files of their own beside it. Times are milliseconds since 1970.

CREATE TABLE people (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    user         TEXT NOT NULL,
    folded       TEXT NOT NULL UNIQUE,      -- the name to sign in with, in small letters: "Ana" and "ana" are one
    name         TEXT NOT NULL,
    folded_name  TEXT NOT NULL UNIQUE,      -- it says in a project who did what, so two people cannot have the same
    email        TEXT NOT NULL,
    kind         TEXT NOT NULL,             -- linguist, manager, admin
    active       INTEGER NOT NULL,
    new_password INTEGER NOT NULL,
    former       TEXT NOT NULL DEFAULT '[]',  -- JSON: the names that others saw before, which projects still have
    forgotten    INTEGER NOT NULL DEFAULT 0,  -- 1: nobody knows any more who it was; the name says nothing
    names        TEXT                         -- JSON: names that are still to be taken out of the files
);

-- How somebody signs in. Now only "password"; an account of a company and a second factor are other rows.
CREATE TABLE ways (
    person INTEGER NOT NULL REFERENCES people ON DELETE CASCADE,
    kind   TEXT NOT NULL,
    data   TEXT NOT NULL,                   -- of a password only its hash (Argon2id)
    PRIMARY KEY (person, kind)
) WITHOUT ROWID;

CREATE TABLE sessions (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    person  INTEGER NOT NULL REFERENCES people ON DELETE CASCADE,
    token   BLOB NOT NULL UNIQUE,           -- only its hash: whoever reads this file cannot sign in with it
    device  TEXT NOT NULL,
    address TEXT NOT NULL,
    since   INTEGER NOT NULL,
    used    INTEGER NOT NULL
);

CREATE TABLE projects (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    name      TEXT NOT NULL,
    source    TEXT NOT NULL,
    targets   TEXT NOT NULL,                -- JSON
    added     INTEGER NOT NULL,
    added_by  INTEGER REFERENCES people,
    removed   INTEGER,                      -- when it was taken away; its file is still there
    in_turn   INTEGER NOT NULL DEFAULT 0,
    ends      INTEGER NOT NULL DEFAULT 0,
    version   INTEGER NOT NULL DEFAULT 0,   -- of its team
    terms     INTEGER NOT NULL DEFAULT 0,   -- 1: only managers add terms
    cuts      INTEGER NOT NULL DEFAULT 0    -- 1: not only managers join and split segments
);

CREATE TABLE managers (
    project INTEGER NOT NULL REFERENCES projects ON DELETE CASCADE,
    person  INTEGER NOT NULL REFERENCES people ON DELETE CASCADE,
    PRIMARY KEY (project, person)
) WITHOUT ROWID;

CREATE TABLE assignments (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    project   INTEGER NOT NULL REFERENCES projects ON DELETE CASCADE,
    person    INTEGER NOT NULL REFERENCES people ON DELETE CASCADE,
    part      TEXT NOT NULL,
    language  TEXT NOT NULL,
    document  INTEGER,                      -- NULL: every document
    slice     TEXT,                         -- NULL: all of it
    deadline  INTEGER,
    delivered INTEGER
);
CREATE INDEX assignments_of_project ON assignments (project);

-- What was done, by whom and from where, for 90 days.
CREATE TABLE book (
    at      INTEGER NOT NULL,
    person  INTEGER,
    address TEXT NOT NULL,
    what    TEXT NOT NULL,
    about   TEXT NOT NULL
);
CREATE INDEX book_in_order ON book (at);
