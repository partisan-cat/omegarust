-- The library: TMs and term bases. Their files are in "library", by their id; no name ever becomes a file's.
CREATE TABLE resources (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    sort        TEXT NOT NULL,              -- tm, terms
    name        TEXT NOT NULL,
    folded      TEXT NOT NULL,
    source      TEXT NOT NULL,
    target      TEXT NOT NULL,
    client      TEXT NOT NULL,
    subject     TEXT NOT NULL,
    domain      TEXT NOT NULL,
    description TEXT NOT NULL,
    added       INTEGER NOT NULL,
    added_by    INTEGER REFERENCES people,
    removed     INTEGER                     -- when it was taken away; its file is still there
);
CREATE UNIQUE INDEX resources_by_name ON resources (sort, folded) WHERE removed IS NULL;

-- Which of them a project uses for a language, in their order.
CREATE TABLE uses (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    project  INTEGER NOT NULL REFERENCES projects ON DELETE CASCADE,
    language TEXT NOT NULL,
    resource INTEGER NOT NULL REFERENCES resources ON DELETE CASCADE,
    writes   INTEGER NOT NULL,              -- 1: what is confirmed, or new terms, go into it
    UNIQUE (project, language, resource)
);
CREATE INDEX uses_of_resource ON uses (resource);
