-- OmegaQ project file, version 9. Texts are UTF-8; places in them are counted in bytes; times are milliseconds since
-- 1970 (UTC). A text has U+FFFC where a tag is, and its tags are JSON beside it (see text.rs).

CREATE TABLE project (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE languages (
    id     INTEGER PRIMARY KEY,
    code   TEXT NOT NULL,
    source INTEGER NOT NULL,           -- 1: the language translated from
    UNIQUE (code, source)
);

CREATE TABLE people (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);

-- Sentence rules, whole, so that the project cuts the same on any computer and with any later version.
CREATE TABLE rules (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    srx  TEXT NOT NULL
);

CREATE TABLE documents (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    name     TEXT NOT NULL UNIQUE,
    format   TEXT NOT NULL,
    options  TEXT NOT NULL,            -- JSON: how it was read
    rules    INTEGER REFERENCES rules, -- NULL: not cut, a segment for each paragraph
    added_at INTEGER NOT NULL,
    added_by INTEGER REFERENCES people,
    bytes    BLOB NOT NULL,            -- the file itself
    removed  TEXT,                     -- its name when it was taken out; NULL: it is in the project (not in version 7)
    removed_at INTEGER,
    removed_by INTEGER REFERENCES people,
    -- An earlier version of a document that got a new one: of which, and what was chosen then (JSON). It is among the
    -- removed ones, with the time and the person of the new version. Version 8 did not have them.
    version_of INTEGER REFERENCES documents ON DELETE CASCADE,
    version    TEXT
);

CREATE TABLE document_languages (
    document INTEGER NOT NULL REFERENCES documents ON DELETE CASCADE,
    language INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    forms    INTEGER,                  -- how many plural forms, where the format has them
    PRIMARY KEY (document, language)
) WITHOUT ROWID;

-- The TMs in use, each for one language. Version 1 did not have them.
CREATE TABLE memories (
    id       INTEGER PRIMARY KEY,
    language INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    path     TEXT NOT NULL,            -- of the TM's file; beside the project if it is only a name
    writes   INTEGER NOT NULL,         -- 1: confirmed translations go into it
    UNIQUE (language, path)
);

-- The term bases in use, in their order. Version 3 did not have them.
CREATE TABLE term_bases (
    id       INTEGER PRIMARY KEY,
    language INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    path     TEXT NOT NULL,            -- like that of a TM
    writes   INTEGER NOT NULL,         -- 1: new terms go into it
    UNIQUE (language, path)
);

-- A paragraph, an entry, a cell: what the file gives as one text.
CREATE TABLE units (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    document   INTEGER NOT NULL REFERENCES documents ON DELETE CASCADE,
    position   INTEGER NOT NULL,
    key        TEXT NOT NULL,
    name       TEXT NOT NULL,
    context    TEXT NOT NULL,
    form       INTEGER,
    source     TEXT NOT NULL,
    tags       TEXT,
    previous   TEXT,                   -- the source that the file's translation was made for
    notes      TEXT,
    max_length INTEGER,
    cut        INTEGER NOT NULL,       -- 1: the file itself cut it, so it is not joined or split
    look       TEXT,                   -- how all of it looks: "b i" (face.rs)
    room       TEXT,                   -- JSON: the text style and the width in pixels, if the file says them (limits)
    UNIQUE (document, key)
);
CREATE INDEX units_in_order ON units (document, position);

-- The translations that were in the file.
CREATE TABLE file_translations (
    unit     INTEGER NOT NULL REFERENCES units ON DELETE CASCADE,
    language INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    text     TEXT NOT NULL,
    tags     TEXT,
    fuzzy    INTEGER NOT NULL,
    placed   INTEGER NOT NULL,         -- 1: its segments got it
    PRIMARY KEY (unit, language)
) WITHOUT ROWID;

-- A sentence: a part of a unit's source. Rows are never removed, and their ids are never used again. Their places
-- change only when tags are marked in the source, whose characters then change place.
CREATE TABLE segments (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    unit        INTEGER NOT NULL REFERENCES units ON DELETE CASCADE,
    first       INTEGER NOT NULL,
    last        INTEGER NOT NULL,
    shared      INTEGER NOT NULL       -- 1: from the import, for every language without a cut of its own
);
CREATE INDEX segments_of_unit ON segments (unit, first);

-- A language in which someone joined or split segments of a unit: the segments it has there instead of the shared ones.
CREATE TABLE own_cuts (
    language INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    unit     INTEGER NOT NULL REFERENCES units ON DELETE CASCADE,
    segment  INTEGER NOT NULL REFERENCES segments ON DELETE CASCADE,
    PRIMARY KEY (language, unit, segment)
) WITHOUT ROWID;

-- Which segments a joined or split one was made of.
CREATE TABLE segment_origins (
    segment INTEGER NOT NULL REFERENCES segments ON DELETE CASCADE,
    origin  INTEGER NOT NULL REFERENCES segments ON DELETE CASCADE,
    PRIMARY KEY (segment, origin)
) WITHOUT ROWID;

CREATE TABLE translations (
    segment    INTEGER NOT NULL REFERENCES segments ON DELETE CASCADE,
    language   INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    text       TEXT,                   -- registered: what is exported and goes to the memory
    tags       TEXT,
    origin     TEXT,
    draft      TEXT,                   -- typed and not confirmed
    draft_tags TEXT,
    locked     INTEGER NOT NULL DEFAULT 0,
    by1 INTEGER REFERENCES people, at1 INTEGER, -- confirmed by the translator
    by2 INTEGER REFERENCES people, at2 INTEGER, -- by reviewer 1
    by3 INTEGER REFERENCES people, at3 INTEGER, -- by reviewer 2
    changed_by INTEGER REFERENCES people,
    changed_at INTEGER,
    version    INTEGER NOT NULL DEFAULT 1,
    tracked    TEXT,                   -- JSON: the text shown, with who added and who took out what (tracked.rs)
    PRIMARY KEY (segment, language)
) WITHOUT ROWID;

-- A translation whose source has changed since, or that a new version of the document did not take. Version 8 did not
-- have it.
CREATE TABLE earlier (
    segment     INTEGER NOT NULL REFERENCES segments ON DELETE CASCADE,
    language    INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    source      TEXT NOT NULL,
    source_tags TEXT,
    text        TEXT NOT NULL,
    tags        TEXT,
    person      INTEGER REFERENCES people, -- who wrote the translation
    at          INTEGER,                   -- and when
    confirmed   INTEGER NOT NULL,          -- by how many steps it was
    replaced_at INTEGER NOT NULL,          -- when the new version came
    PRIMARY KEY (segment, language)
) WITHOUT ROWID;

CREATE TABLE history (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    segment  INTEGER NOT NULL REFERENCES segments ON DELETE CASCADE,
    language INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    at       INTEGER NOT NULL,
    person   INTEGER REFERENCES people,
    what     TEXT NOT NULL,
    step     INTEGER,
    text     TEXT,
    tags     TEXT
);
CREATE INDEX history_of_segment ON history (segment, language);

CREATE TABLE comments (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    segment  INTEGER NOT NULL REFERENCES segments ON DELETE CASCADE,
    language INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    at       INTEGER NOT NULL,
    person   INTEGER REFERENCES people,
    text     TEXT NOT NULL
);
CREATE INDEX comments_of_segment ON comments (segment, language);

CREATE TABLE lqa_errors (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    segment  INTEGER NOT NULL REFERENCES segments ON DELETE CASCADE,
    language INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    at       INTEGER NOT NULL,
    person   INTEGER REFERENCES people,
    category TEXT NOT NULL,
    severity TEXT NOT NULL,
    note     TEXT NOT NULL,
    -- the translation as it was, and as it should be. Version 9 did not have these
    before        TEXT,
    before_tags   TEXT,
    proposal      TEXT,
    proposal_tags TEXT,
    state         TEXT NOT NULL DEFAULT 'open',    -- "open", "corrected", "rejected"
    answer        TEXT NOT NULL DEFAULT '',
    answered_by   INTEGER REFERENCES people,
    answered_at   INTEGER
);
CREATE INDEX lqa_errors_of_segment ON lqa_errors (segment, language);

-- What QA found and somebody said is right. Version 3 did not have it.
CREATE TABLE qa_ignored (
    segment  INTEGER NOT NULL REFERENCES segments ON DELETE CASCADE,
    language INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    what     TEXT NOT NULL,            -- the check
    detail   TEXT NOT NULL,            -- the tag, the term...
    target   INTEGER NOT NULL,         -- a number made of the translation: another translation is looked at again
    person   INTEGER REFERENCES people,
    at       INTEGER NOT NULL,
    PRIMARY KEY (segment, language, what, detail, target)
) WITHOUT ROWID;

-- Parts of texts that somebody coloured. Version 5 did not have them.
CREATE TABLE highlights (
    id       INTEGER PRIMARY KEY AUTOINCREMENT,
    segment  INTEGER NOT NULL REFERENCES segments ON DELETE CASCADE,
    language INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    side     INTEGER NOT NULL,         -- 0: the source, 1: the translation
    first    INTEGER NOT NULL,         -- where it was then: it is looked for again when the text changes
    colour   INTEGER NOT NULL,         -- 1 to 5
    text     TEXT NOT NULL,
    person   INTEGER REFERENCES people,
    at       INTEGER NOT NULL
);
CREATE INDEX highlights_of_segment ON highlights (segment, language);

-- Segments of several documents as one list, for one person in one language. Version 6 did not have them.
CREATE TABLE views (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    language   INTEGER NOT NULL REFERENCES languages ON DELETE CASCADE,
    person     INTEGER NOT NULL REFERENCES people,
    name       TEXT NOT NULL,
    conditions TEXT NOT NULL,          -- JSON: what decided on the segments, to make it again (view.rs)
    segments   TEXT NOT NULL,          -- JSON: their ids, in the view's order
    words      INTEGER NOT NULL,       -- of their sources, when it was made
    made_at    INTEGER NOT NULL,       -- or made again
    UNIQUE (language, person, name)
);
