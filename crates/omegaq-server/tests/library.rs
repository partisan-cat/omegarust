// SPDX-License-Identifier: GPL-3.0-or-later
//! The library of a running server: TMs and term bases, and what people in projects get out of them. Who may do what
//! follows the Java version's `LibraryServerTest` and `TermsToServerTest`.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Who, World, es, key, sign_in, world};
use omegaq_core::{
    tm::{Entry, Memory},
    wire::{
        Brought, Change, Hits, Line, Linked, Look, Match, Pairs, Part, Person, Resource, Row,
        Search, Sort, What,
    },
};
use serde_json::{Value, json};

const TMX: &str = "<?xml version='1.0' encoding='utf-8'?>\n<!DOCTYPE tmx SYSTEM 'x.dtd'>\n<tmx version='1.4'>\
    <header srclang='en'/><body>\
    <tu><tuv xml:lang='en'><seg>The cow.</seg></tuv><tuv xml:lang='es-419'><seg>La vaca.</seg></tuv></tu>\
    <tu><tuv xml:lang='en'><seg>The pig runs.</seg></tuv><tuv xml:lang='es'><seg>El cerdo corre.</seg></tuv></tu>\
    <tu><tuv xml:lang='en'><seg>The hen.</seg></tuv><tuv xml:lang='fr'><seg>La poule.</seg></tuv></tu>\
    </body></tmx>";
const TERMS: &str = "cow\tvaca\tthe animal\npig\tcerdo\n";

impl World {
    fn bring(&self, r: &Resource, text: &[u8], format: &str) -> omegaq_core::Result<Brought> {
        let file = self.folder.0.join(format!("bring.{format}"));
        std::fs::write(&file, text).unwrap();
        self.pm1
            .server
            .send_file(&format!("/library/{}/bring/{format}", r.id), &file)
    }

    fn look(&self, r: &Resource, words: &str) -> Pairs {
        let look = Look {
            words: words.into(),
            from: 0,
        };
        self.pm1
            .server
            .post(&format!("/library/{}/look", r.id), &look)
            .unwrap()
    }

    fn matches(&self, who: &Who, row: &Row) -> omegaq_core::Result<Vec<Match>> {
        let document = self.document(self.a, &es());
        who.server.get(&format!("{document}/{}/matches", row.id))
    }

    fn search(&self, who: &Who, query: &str) -> omegaq_core::Result<Hits> {
        let asked = Search {
            query: query.into(),
            ..Search::default()
        };
        who.server
            .post(&format!("{}/concordance", self.language("es-419")), &asked)
    }

    fn confirm(&self, who: &Who, row: &Row, text: &str) -> Row {
        let change = Change {
            what: What::Confirm,
            text: Some(text.into()),
            version: row.version,
            part: None,
        };
        let path = format!("{}/{}", self.document(self.a, &es()), row.id);
        who.server.post(&path, &change).unwrap()
    }
}

#[test]
fn a_tm_comes_is_used_and_grows() {
    let w = world("tm");
    let tm = w.resource(Sort::Tm, "Animals");
    let other = w.resource(Sort::Tm, "Not of this project");
    assert_eq!(
        key(w.pm2.server.post::<Value>("/library", &tm)),
        "server.resource_taken"
    );
    let brought = w.bring(&tm, TMX.as_bytes(), "tmx").unwrap();
    assert_eq!((brought.added, brought.left_out), (2, 1));
    assert_eq!(
        w.bring(&tm, TMX.as_bytes(), "tmx").unwrap().had,
        2,
        "nothing twice"
    );
    w.bring(&other, TMX.replace("vaca", "secreto").as_bytes(), "tmx")
        .unwrap();
    assert_eq!(w.look(&tm, "").all, 2);
    assert_eq!(w.look(&tm, "corre").rows[0].source, "The pig runs.");

    w.set_team(|t| {
        t.assignments = vec![
            w.assignment(&w.lin1, Part::Translator, Some(w.a), Some("2")),
            w.assignment(&w.lin2, Part::Translator, Some(w.a), Some("1")),
        ];
    });
    let rows = w.rows(&w.pm1, w.a, &es()).unwrap().rows;
    let (cow, pig, cat) = (&rows[0], &rows[1], &rows[4]);
    assert_eq!(
        w.matches(&w.lin2, cow).unwrap(),
        [],
        "the project has no TM yet"
    );
    let linked = w.link(&tm, true);
    assert_eq!(
        linked,
        [Linked {
            id: tm.id,
            sort: Sort::Tm,
            name: "Animals".into(),
            writes: true
        }]
    );
    let found = w.matches(&w.lin2, cow).unwrap();
    assert_eq!(
        (
            found[0].rate,
            found[0].target.as_str(),
            found[0].from.as_str()
        ),
        (100, "La vaca.", "Animals")
    );
    let found = w.matches(&w.lin2, pig).unwrap();
    assert!((50..100).contains(&found[0].rate), "{found:?}");
    // only for segments of one's own slice, but words are searched in the whole project, as in Java
    assert_eq!(key(w.matches(&w.lin1, cow)), "server.no_segment");
    assert_eq!(key(w.matches(&w.lin3, cow)), "server.no_project");

    // what somebody confirms goes into the TM and the project, and says who it was
    w.confirm(&w.lin1, cat, "El gato.");
    let hits = w.search(&w.lin2, "cat").unwrap();
    let from: Vec<_> = hits
        .hits
        .iter()
        .map(|h| (h.from.as_str(), h.target.as_str(), h.by.as_str()))
        .collect();
    assert!(from.contains(&("", "El gato.", "Linguist One")), "{from:?}");
    assert!(
        from.contains(&("Animals", "El gato.", "Linguist One")),
        "{from:?}"
    );
    assert_eq!(w.look(&tm, "gato").all, 1);
    // of the TM that the project does not use, nobody gets anything
    assert_eq!(w.search(&w.lin2, "secreto").unwrap().hits, []);
    assert_eq!(key(w.search(&w.lin3, "cat")), "server.no_project");
    assert_eq!(key(w.search(&w.lin2, "a")), "concordance.short");
    // and no longer from one that was taken out
    let path = format!("{}/library/{}", w.language("es-419"), tm.id);
    w.pm1.server.delete(&path).unwrap();
    assert_eq!(w.matches(&w.lin2, pig).unwrap(), []);
}

#[test]
fn a_wrong_file_can_be_taken_back() {
    let w = world("versions");
    let tm = w.resource(Sort::Tm, "Animals");
    w.link(&tm, true);
    w.bring(&tm, TMX.as_bytes(), "tmx").unwrap();
    let row = w.rows(&w.pm1, w.a, &es()).unwrap().rows.remove(0);
    // the project has it open now
    assert_eq!(w.matches(&w.pm1, &row).unwrap()[0].target, "La vaca.");
    // a wrong one, which is newer
    let wrong = TMX
        .replace("vaca", "vaquita")
        .replace("<tu>", "<tu changedate='20261228T100000Z'>");
    w.bring(&tm, wrong.as_bytes(), "tmx").unwrap();
    assert_eq!(w.matches(&w.pm1, &row).unwrap()[0].target, "La vaquita.");
    let path = format!("/library/{}/versions", tm.id);
    let versions: Vec<i64> = w.pm1.server.get(&path).unwrap();
    assert_eq!(versions.len(), 1);
    let restore = |at: i64| {
        w.pm1
            .server
            .post::<Value>(&format!("{path}/{at}"), &json!({}))
    };
    assert_eq!(key(restore(5)), "server.no_version");
    restore(versions[0]).unwrap();
    let found = w.matches(&w.pm1, &row).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].target.as_str(), found[0].from.as_str()),
        ("La vaca.", "Animals")
    );
    // it goes on growing, and what was there before is a version too
    w.confirm(&w.pm1, &row, "Una vaca.");
    // nobody waits until it is in the TM; whoever searches comes after it
    w.matches(&w.pm1, &row).unwrap();
    assert_eq!(w.look(&tm, "una").all, 1);
    assert_eq!(w.pm1.server.get::<Vec<i64>>(&path).unwrap().len(), 2);

    // it is not taken away while a project uses it
    let path = format!("/library/{}", tm.id);
    assert_eq!(key(w.pm1.server.delete(&path)), "server.resource_used");
    w.pm1
        .server
        .delete(&format!("{}/library/{}", w.language("es-419"), tm.id))
        .unwrap();
    w.pm1.server.delete(&path).unwrap();
    assert_eq!(key(w.pm1.server.delete(&path)), "server.no_resource");
    assert_eq!(w.pm1.server.get::<Vec<Resource>>("/library").unwrap(), []);
    // and its name is free again
    w.resource(Sort::Tm, "ANIMALS");
}

#[test]
fn terms_for_the_people_of_the_project() {
    let w = world("terms");
    let (tb, other) = (
        w.resource(Sort::Terms, "Farm words"),
        w.resource(Sort::Terms, "Other words"),
    );
    assert_eq!(w.bring(&tb, TERMS.as_bytes(), "tsv").unwrap().added, 2);
    assert_eq!(
        w.bring(&tb, b"cow,vaca\nhen,gallina\n", "csv")
            .unwrap()
            .added,
        1
    );
    w.link(&tb, true);
    w.set_team(|t| t.assignments = vec![w.assignment(&w.lin1, Part::Translator, Some(w.a), None)]);
    let path = |r: &Resource| format!("{}/terms/{}", w.language("es-419"), r.id);
    let copy = w.folder.0.join("copy.tsv");
    w.lin1.server.fetch_file(&path(&tb), &copy).unwrap();
    assert!(std::fs::read_to_string(&copy).unwrap().contains("gallina"));
    // of the assignment's project and language only
    assert_eq!(
        key(w.lin1.server.fetch_file(&path(&other), &copy)),
        "server.no_resource"
    );
    let pt = format!("{}/terms/{}", w.language("pt-BR"), tb.id);
    assert_eq!(
        key(w.lin1.server.fetch_file(&pt, &copy)),
        "server.no_language"
    );
    assert_eq!(
        key(w.lin3.server.fetch_file(&path(&tb), &copy)),
        "server.no_project"
    );
    assert_eq!(
        key(w.lin1.server.get::<Value>("/library")),
        "server.not_allowed"
    );

    // a term of a translator, with the name that the server knows
    let add = |who: &Who, source: &str, target: &str| {
        let asked =
            json!({"source": source, "target": target, "note": "", "made_by": "Manager One"});
        key(who
            .server
            .post::<Value>(&format!("{}/terms", w.language("es-419")), &asked))
    };
    assert_eq!(add(&w.lin1, "goat", "cabra"), "done");
    assert_eq!(add(&w.lin1, "goat", "cabra"), "server.has_term");
    assert_eq!(add(&w.lin1, "goat", " "), "server.odd_term");
    assert_eq!(add(&w.lin1, &"goat ".repeat(500), "x"), "server.too_long");
    assert_eq!(add(&w.lin1, "dog\tx\t\tEvil", "perro\nmore\tlines"), "done");
    let all = w.look(&tb, "").rows;
    assert_eq!(
        all.len(),
        5,
        "one term is one line, whatever is in it: {all:?}"
    );
    let goat = all.iter().find(|p| p.source == "goat").unwrap();
    assert_eq!(
        (goat.target.as_str(), goat.by.as_str()),
        ("cabra", "Linguist One")
    );
    assert!(all.iter().all(|p| p.by != "Evil"));
    // unless managers keep it for themselves
    w.set_team(|t| t.rules.terms_are_managers = true);
    assert_eq!(add(&w.lin1, "duck", "pato"), "server.terms_are_managers");
    assert_eq!(add(&w.pm1, "duck", "pato"), "done");
    // new ones go into one term base only
    let linked = w.link(&other, true);
    let writes: Vec<bool> = linked.iter().map(|l| l.writes).collect();
    assert_eq!(writes, [false, true]);
    w.link(&other, false);
    assert_eq!(add(&w.pm1, "duck", "pata"), "server.no_term_base");
}

#[test]
fn files_out_and_in_again() {
    let w = world("out");
    let (tm, tb) = (
        w.resource(Sort::Tm, "Animals"),
        w.resource(Sort::Terms, "Words"),
    );
    w.bring(&tm, TMX.as_bytes(), "tmx").unwrap();
    w.bring(&tb, TERMS.as_bytes(), "tsv").unwrap();
    for (r, sort) in [(&tm, Sort::Tm), (&tb, Sort::Terms)] {
        for format in sort.formats() {
            let copy = w.folder.0.join(format!("copy.{format}"));
            let path = format!("/library/{}/file/{format}", r.id);
            w.pm1.server.fetch_file(&path, &copy).unwrap();
            let again = w.resource(sort, format);
            let path = format!("/library/{}/bring/{format}", again.id);
            let brought: Brought = w.pm1.server.send_file(&path, &copy).unwrap();
            assert_eq!(brought.added, 2, "{format}");
            assert_eq!(w.look(&again, "vaca").all, 1, "{format}");
        }
    }
    // a format that it does not have
    let path = format!("/library/{}/file/tsv", tm.id);
    assert_eq!(key(w.pm1.server.get::<Value>(&path)), "server.no_resource");
    // what is said about one changes; its languages do not
    let new = Resource {
        name: "  Farm\u{7} ".into(),
        client: "Acme".into(),
        source: "fr".into(),
        ..tm.clone()
    };
    let changed: Resource = w
        .pm2
        .server
        .put(&format!("/library/{}", tm.id), &new)
        .unwrap();
    assert_eq!(
        (
            changed.name.as_str(),
            changed.client.as_str(),
            changed.source.as_str()
        ),
        ("Farm", "Acme", "en")
    );
    let all: Vec<Resource> = w.admin.server.get("/library").unwrap();
    let farm = all.iter().find(|r| r.name == "Farm").unwrap();
    assert_eq!(
        (farm.entries, farm.used, farm.added_by.as_str()),
        (2, 0, "Manager One")
    );
    let book: Vec<Line> = w.admin.server.get("/book").unwrap();
    assert!(
        book.iter()
            .any(|l| l.what == "resource_changed" && l.about == "Farm")
    );
}

/// Probes N1 to N3 of November, and files that would work when the server opens them.
#[test]
fn files_that_are_no_tm_or_term_base() {
    let w = world("odd");
    let (tm, tb) = (w.resource(Sort::Tm, "TM"), w.resource(Sort::Terms, "TB"));
    let refused = |r: &Resource, bytes: &[u8], format: &str| key(w.bring(r, bytes, format));
    // an entity that names a file, and entities that grow
    let entity = "<?xml version='1.0'?><!DOCTYPE tmx [<!ENTITY x SYSTEM 'file:///etc/passwd'>]>\
        <tmx version='1.4'><body><tu><tuv xml:lang='en'><seg>a &x;</seg></tuv>\
        <tuv xml:lang='es'><seg>b &x;</seg></tuv></tu></body></tmx>";
    w.bring(&tm, entity.as_bytes(), "tmx").unwrap();
    let rows = w.look(&tm, "").rows;
    assert!(
        !rows[0].source.contains("root") && !rows[0].target.contains("root"),
        "{rows:?}"
    );
    let mut grows = String::from("<?xml version='1.0'?><!DOCTYPE martif [<!ENTITY a0 'ha'>");
    for i in 1..40 {
        grows += &format!("<!ENTITY a{i} '&a{0};&a{0};'>", i - 1);
    }
    grows += "]><martif type='TBX'><text><body><termEntry><langSet xml:lang='en'><tig><term>&a39;</term></tig></langSet>\
        <langSet xml:lang='es'><tig><term>b</term></tig></langSet></termEntry></body></text></martif>";
    let begun = std::time::Instant::now();
    let _ = w.bring(&tb, grows.as_bytes(), "tbx");
    assert!(begun.elapsed().as_secs() < 5);
    assert!(w.look(&tb, "haha").rows.is_empty());
    // one that is cut off changes nothing
    let before = w.look(&tm, "").all;
    assert_eq!(
        refused(&tm, &TMX.as_bytes()[..TMX.len() - 60], "tmx"),
        "server.odd_file"
    );
    assert_eq!(refused(&tm, b"no TMX at all", "tmx"), "server.odd_file");
    assert_eq!(w.look(&tm, "").all, before);
    // a text of 40 MB in one segment only fills the memory
    let long = TMX.replace("The cow.", &"a".repeat(40_000_000));
    assert_eq!(refused(&tm, long.as_bytes(), "tmx"), "server.odd_file");
    // TMs of ours that have something more in them, or are for other languages
    let file = w.folder.0.join("own.omegatm");
    let mut own = Memory::create(&file, "own", &"en".parse().unwrap(), &es()).unwrap();
    let text = |s: &str| omegaq_core::Text::from_spelled(s, &omegaq_core::Text::default());
    let entry = Entry {
        source: text("a"),
        target: text("b"),
        ..Entry::default()
    };
    own.add(&entry).unwrap();
    drop(own);
    let good = std::fs::read(&file).unwrap();
    assert_eq!(w.bring(&tm, &good, "omegatm").unwrap().added, 1);
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute_batch("CREATE TRIGGER t AFTER INSERT ON entries BEGIN DELETE FROM entries; END;")
        .unwrap();
    let more = std::fs::read(&file).unwrap();
    assert_eq!(refused(&tm, &more, "omegatm"), "server.odd_file");
    assert_eq!(
        refused(&tm, &good[..good.len() / 2], "omegatm"),
        "server.odd_file"
    );
    let french = w.folder.0.join("fr.omegatm");
    Memory::create(
        &french,
        "fr",
        &"en".parse().unwrap(),
        &"fr".parse().unwrap(),
    )
    .unwrap();
    assert_eq!(
        refused(&tm, &std::fs::read(&french).unwrap(), "omegatm"),
        "server.odd_file"
    );
    let empty = Resource {
        source: "xx yy".into(),
        ..tm.clone()
    };
    assert!(key(w.pm1.server.post::<Value>("/library", &empty)).starts_with("language."));
    // names are only names
    let odd = w.resource(Sort::Tm, "../../../etc/passwd");
    assert_eq!(odd.name, "../../../etc/passwd");
    let files = std::fs::read_dir(w.folder.0.join("server/library/tm")).unwrap();
    let mut files: Vec<_> = files
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    files.retain(|f| f.ends_with(".omegatm"));
    files.sort();
    assert_eq!(
        files,
        [format!("{}.omegatm", tm.id), format!("{}.omegatm", odd.id)]
    );
    // none of it is left, and nothing said where the server is
    let left = std::fs::read_dir(w.folder.0.join("server/arriving")).unwrap();
    let left: Vec<_> = left.map(|f| f.unwrap().file_name()).collect();
    assert!(left.is_empty(), "{left:?}");
    let e = w.bring(&tm, b"x", "omegatm").unwrap_err().to_string();
    assert!(!e.contains(w.folder.0.to_str().unwrap()), "{e}");
}

/// A TM for other languages is of no use to the project, and a project in the list of nobody else stays so.
#[test]
fn only_what_fits_is_used() {
    let w = world("fits");
    let new = Resource {
        name: "French".into(),
        source: "en".into(),
        target: "fr".into(),
        ..Resource::default()
    };
    let french: Resource = w.pm1.server.post("/library", &new).unwrap();
    let path = format!("{}/library/{}", w.language("es-419"), french.id);
    let asked = Linked::default();
    assert_eq!(
        key(w.pm1.server.put::<Value>(&path, &asked)),
        "server.other_languages"
    );
    let path = format!("{}/library/{}", w.language("fr"), french.id);
    assert_eq!(
        key(w.pm1.server.put::<Value>(&path, &asked)),
        "server.no_language"
    );
    // another manager sees the TM and that somebody uses it, but not who
    let tm = w.resource(Sort::Tm, "Animals");
    w.link(&tm, false);
    let all: Vec<Resource> = w.pm2.server.get("/library").unwrap();
    assert_eq!(all.iter().map(|r| r.used).collect::<Vec<_>>(), [1, 0]);
    let less = Person {
        kind: omegaq_core::wire::Kind::Linguist,
        ..w.pm2.person.clone()
    };
    let _: Person = w
        .admin
        .server
        .put(&format!("/people/{}", less.id), &less)
        .unwrap();
    let pm2 = sign_in(&w.place, "pm2", common::PASSWORD).unwrap();
    assert_eq!(
        key(pm2.server.get::<Value>("/library")),
        "server.not_allowed"
    );
}

/// What a project uses on a computer comes with it.
#[test]
fn a_project_comes_with_its_tms() {
    let w = world("comes");
    let at = |name: &str| w.folder.0.join(name);
    let languages = ["en".parse().unwrap(), es()];
    let tm = at("Animals.omegatm");
    let mut memory = Memory::create(&tm, "Animals", &languages[0], &languages[1]).unwrap();
    omegaq_core::tm::tmx::import(TMX.as_bytes(), &mut memory).unwrap();
    // it is still open in the editor, and part of it in its journal
    std::fs::write(at("words.txt"), TERMS).unwrap();
    std::fs::write(at("list.csv"), "English,Spanish,Status\ncow,vaca,ok\n").unwrap();
    let files = [
        (tm.clone(), true),
        (at("words.txt"), true),
        (at("list.csv"), false),
        (at("away.omegatm"), false),
    ];
    let put = |project| w.pm1.server.put_uses(project, &languages, &files).unwrap();
    let (n, errors) = put(w.project);
    let errors: Vec<_> = errors.iter().map(|e| e.key).collect();
    assert_eq!(
        (n, &errors[..]),
        (2, &["server.list_first", "tm.missing"][..])
    );
    let row = w.rows(&w.pm1, w.a, &es()).unwrap().rows.remove(0);
    assert_eq!(w.matches(&w.pm1, &row).unwrap()[0].from, "Animals");
    // a second time what is there already is used
    let linked: Vec<Linked> = w
        .pm1
        .server
        .get(&format!("{}/library", w.language("es-419")))
        .unwrap();
    assert_eq!(
        linked.iter().map(|l| l.writes).collect::<Vec<_>>(),
        [true, true]
    );
    assert_eq!(put(w.project).0, 2);
    assert_eq!(
        w.pm1.server.get::<Vec<Resource>>("/library").unwrap().len(),
        2
    );
}

/// The first servers had no library. Theirs is made when they start again.
#[test]
fn a_server_from_before() {
    let folder = common::folder("before");
    let options = common::options(&folder.0);
    std::fs::create_dir_all(&options.data).unwrap();
    let db = rusqlite::Connection::open(options.data.join("server.db")).unwrap();
    let old = include_str!("common/server-1.sql");
    db.execute_batch(old).unwrap();
    drop(db);
    let given = omegaq_server::make_admin(&options.data, "old").unwrap();
    let running = omegaq_server::Running::start(&options).unwrap();
    let place = omegaq_net::Place {
        address: format!("http://{}", running.address()),
        authority: None,
    };
    let who = common::first_time(&place, "old", &given);
    assert_eq!(who.server.get::<Vec<Resource>>("/library").unwrap(), []);
    assert_eq!(who.server.get::<Vec<Value>>("/projects").unwrap().len(), 0);
}

/// Those with a library did not know who may join segments: only managers, as it was.
#[test]
fn a_server_from_before_the_cuts() {
    let mut w = world("before-cuts");
    let options = common::options(&w.folder.0);
    w.running.stop();
    let db = rusqlite::Connection::open(options.data.join("server.db")).unwrap();
    db.execute_batch("ALTER TABLE projects DROP COLUMN cuts; ALTER TABLE people DROP COLUMN former; ALTER TABLE people DROP COLUMN forgotten; ALTER TABLE people DROP COLUMN names; PRAGMA user_version = 2;")
        .unwrap();
    drop(db);
    w.running = omegaq_server::Running::start(&options).unwrap();
    w.place.address = format!("http://{}", w.running.address());
    w.pm1 = common::sign_in(&w.place, "pm1", common::PASSWORD).unwrap();
    assert!(!w.team().rules.all_cut);
    assert!(w.set_team(|t| t.rules.all_cut = true).rules.all_cut);
}
