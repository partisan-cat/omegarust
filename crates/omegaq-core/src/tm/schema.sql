-- A TM, version 1. Texts and times are kept as in a project (see project/schema.sql).

CREATE TABLE tm (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE people (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);

-- Each source text once, however many translations it has.
CREATE TABLE sources (
    id     INTEGER PRIMARY KEY,
    text   TEXT NOT NULL,
    tags   TEXT,
    hash   INTEGER NOT NULL,           -- of the text with its tags spelled out, to find the very same text
    length INTEGER NOT NULL,           -- words, numbers and signs
    words  BLOB NOT NULL               -- the words that count, as numbers of 4 bytes (words.rs)
);
CREATE INDEX sources_by_hash ON sources (hash);

CREATE TABLE entries (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    source     INTEGER NOT NULL REFERENCES sources,
    text       TEXT NOT NULL,          -- the translation
    tags       TEXT,
    name       TEXT NOT NULL,          -- the string's own name, or its context
    before     TEXT,                   -- the source before it in its document; NULL: not known, '': nothing
    after      TEXT,
    document   TEXT NOT NULL,
    created_by INTEGER REFERENCES people,
    created_at INTEGER NOT NULL,
    changed_by INTEGER REFERENCES people,
    changed_at INTEGER NOT NULL,
    more       TEXT                    -- JSON: what else a TMX file said
);
CREATE INDEX entries_of_source ON entries (source);

-- Which sources have a word: in blocks, so that a new one changes only the last block.
CREATE TABLE words (
    id    INTEGER PRIMARY KEY,
    word  TEXT NOT NULL UNIQUE,
    count INTEGER NOT NULL             -- in how many sources
);
CREATE TABLE places (
    word    INTEGER NOT NULL REFERENCES words,
    block   INTEGER NOT NULL,          -- the first source in it
    sources BLOB NOT NULL,             -- for each: how far from the one before, and its length (memory.rs)
    PRIMARY KEY (word, block)
) WITHOUT ROWID;
