// SPDX-License-Identifier: GPL-3.0-or-later
//! A run: the server with its people, projects and TMs; then everybody works; then everything is looked at.

use std::{
    collections::HashMap,
    fs::{self, File},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, sleep},
    time::{Duration, Instant},
};

use omegaq_core::{
    Language,
    formats::Options as Reading,
    project::{Cutting, Project, slices::Measure},
    wire::{
        Assignment, Given as Password, Kind, Listed, NewPassword, Part, Person, Resource, Sort,
        Team,
    },
};
use omegaq_net::{Of, Own, Place, Server};

use crate::{
    Result, check,
    data::Data,
    measured::{Sample, Stats, lock, process},
    people::{self, AtWork, Common, Left, Linguist, Managed, sign_in},
};

/// Of accounts that are only here, on a server that only this computer reaches.
const PASSWORD: &str = "only for the load simulation";
const MANAGERS: [&str; 3] = ["pm-watcher", "pm-analyst", "pm-updater"];

pub struct Options {
    /// The program of the server.
    pub server: PathBuf,
    /// A new folder for everything.
    pub out: PathBuf,
    pub minutes: f64,
    /// Seconds for a segment.
    pub pace: f64,
    /// The server is ended hard in the middle, and starts again after a few seconds.
    pub kill: bool,
    /// What is confirmed goes into the large TMs, too.
    pub writes: bool,
}

pub struct Outcome {
    pub about: String,
    pub stats: Stats,
    pub processors: usize,
    /// Texts that were looked for, and those that are nowhere.
    pub given: usize,
    pub lost: Vec<String>,
    pub compared: usize,
    pub differ: usize,
    pub unsent: usize,
    pub only_here: usize,
    pub wrong: Vec<String>,
}

fn say(what: &str) {
    println!("[load] {what}");
}

/// The server's process.
struct Running {
    program: PathBuf,
    data: PathBuf,
    port: u16,
    child: Child,
}

impl Running {
    fn start(program: &Path, data: &Path, port: u16) -> Result<Self> {
        let log = File::options()
            .create(true)
            .append(true)
            .open(data.with_file_name("server.txt"))?;
        let child = Command::new(program)
            .args(["start", "--only-here", "--plain", "--no-backups", "--data"])
            .arg(data)
            .args(["--address", &format!("127.0.0.1:{port}")])
            .stdin(Stdio::null())
            .stderr(log.try_clone()?)
            .stdout(log)
            .spawn()?;
        let mut out = Self {
            program: program.to_owned(),
            data: data.to_owned(),
            port,
            child,
        };
        let begun = Instant::now();
        while omegaq_net::look(&out.address()).is_err() {
            if let Some(ended) = out.child.try_wait()? {
                return Err(format!("the server ended at once ({ended}): see server.txt").into());
            }
            if begun.elapsed() > Duration::from_secs(30) {
                return Err("the server does not answer".into());
            }
            sleep(Duration::from_millis(100));
        }
        Ok(out)
    }

    fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// As when somebody pulls the plug of the program: it cannot tidy up.
    fn end(&mut self) -> Result<()> {
        self.child.kill()?;
        self.child.wait()?;
        Ok(())
    }

    fn again(&mut self) -> Result<()> {
        *self = Self::start(&self.program, &self.data, self.port)?;
        Ok(())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Signs in with the first password, and chooses the one that everybody has.
fn first_time(place: &Place, user: &str, given: &str) -> Result<(Server, Person)> {
    let (server, person) = sign_in(place, user, given)?;
    let new = NewPassword {
        old: given.into(),
        new: PASSWORD.into(),
    };
    let _: serde_json::Value = server.post("/me/password", &new)?;
    Ok((server, person))
}

struct SetUp {
    people: HashMap<String, i64>,
    projects: Vec<Managed>,
    /// Each linguist: the project here, their account, whether they review, and their copy's project and language.
    linguists: Vec<(String, String, bool, Of)>,
}

fn accounts(place: &Place, given: &str, data: &Data) -> Result<HashMap<String, i64>> {
    let (admin, _) = first_time(place, "admin", given)?;
    let linguists = data.projects.iter().flat_map(|p| &p.people);
    let all = MANAGERS.iter().map(|m| (*m, Kind::Manager));
    let all = all.chain(linguists.map(|p| (p.account.as_str(), Kind::Linguist)));
    let mut out = HashMap::new();
    for (user, kind) in all {
        let person = Person {
            user: user.into(),
            name: user.into(),
            kind,
            ..Person::default()
        };
        let made: Password = admin.post("/people", &person)?;
        out.insert(
            user.to_owned(),
            first_time(place, user, &made.password)?.1.id,
        );
    }
    Ok(out)
}

fn set_up(place: &Place, given: &str, data: &Data, o: &Options) -> Result<SetUp> {
    say("Making the accounts...");
    let people = accounts(place, given, data)?;
    let id = |user: &str| people.get(user).copied().ok_or("nobody of that name");
    let (server, _) = sign_in(place, MANAGERS[2], PASSWORD)?;
    let source: Language = data.source_language.parse()?;
    let mut tms = Vec::new();
    for (code, file) in &data.master_tm.files {
        let target: Language = code.parse()?;
        let begun = Instant::now();
        let own = Own::of(&data.file(file))?;
        let (made, brought) = server.put_there(
            &own,
            &format!("Master TM {code}"),
            &[source.clone(), target.clone()],
        )?;
        say(&format!(
            "TM for {code}: {} entries, in {:.0} s",
            brought.added,
            begun.elapsed().as_secs_f64()
        ));
        tms.push((target, made));
    }
    let mut out = SetUp {
        people: HashMap::new(),
        projects: Vec::new(),
        linguists: Vec::new(),
    };
    for p in &data.projects {
        let begun = Instant::now();
        let mut languages: Vec<Language> = Vec::new();
        for one in &p.people {
            let language = one.language.parse()?;
            if !languages.contains(&language) {
                languages.push(language);
            }
        }
        let file = o.out.join(format!("{}.omegaq", p.id));
        let mut project = Project::create(&file, &p.id, &source, &languages, MANAGERS[2])?;
        let bytes = fs::read(data.file(&p.file))?;
        let added = project.add_document(
            &p.document,
            &bytes,
            &Reading::default(),
            &Cutting::Sentences,
        )?;
        let first = languages.first().ok_or("a project without languages")?;
        let mut slicing = project.slicing(added.id, first)?;
        slicing.cut(p.slices_per_language, Measure::Segments);
        project.set_slicing(added.id, &slicing)?;
        project.settle()?;
        drop(project);
        let listed: Listed = server.send_file("/projects", &file)?;
        fs::remove_file(&file)?;
        for (target, tm) in tms.iter().filter(|(t, _)| languages.contains(t)) {
            let tm: &Resource = tm;
            debug_assert_eq!(tm.sort, Sort::Tm);
            server.link(listed.id, target, tm.id, o.writes)?;
        }
        let path = format!("/projects/{}/team", listed.id);
        let mut team: Team = server.get(&path)?;
        team.managers = MANAGERS
            .iter()
            .map(|m| id(m))
            .collect::<std::result::Result<_, _>>()?;
        for one in &p.people {
            let language: Language = one.language.parse()?;
            for slice in one.slices() {
                team.assignments.push(Assignment {
                    id: 0,
                    person: id(&one.account)?,
                    part: if one.reviews() {
                        Part::Reviewer1
                    } else {
                        Part::Translator
                    },
                    language: language.clone(),
                    document: Some(added.id),
                    slice: Some(slice.clone()),
                    deadline: None,
                    delivered: None,
                });
            }
            let of = Of {
                project: listed.id,
                language,
            };
            out.linguists
                .push((p.short().to_owned(), one.account.clone(), one.reviews(), of));
        }
        let _: Team = server.put(&path, &team)?;
        say(&format!(
            "Project {}: {} segments in {} languages, {} people, in {:.0} s",
            p.id,
            added.segments,
            languages.len(),
            p.people.len(),
            begun.elapsed().as_secs_f64()
        ));
        out.projects.push(Managed {
            id: listed.id,
            document: added.id,
            size: p.short().to_owned(),
            languages,
            update: data.file(&p.update.file),
        });
    }
    out.people = people;
    Ok(out)
}

/// Looks at the server's process every few seconds.
fn watch(running: &Mutex<Running>, stats: &Stats, stop: &AtomicBool) {
    let processors = thread::available_parallelism().map_or(1, usize::from);
    #[allow(clippy::cast_precision_loss)]
    let processors = processors as f64;
    let mut before: Option<(u32, f64, Instant)> = None;
    while !stop.load(Ordering::Relaxed) {
        let id = lock(running).child.id();
        let now = Instant::now();
        if let Some((megabytes, seconds)) = process(id) {
            let percent = match before {
                Some((of, then, at)) if of == id => {
                    (seconds - then) / now.duration_since(at).as_secs_f64() / processors * 100.
                }
                _ => 0.,
            };
            lock(&stats.samples).push(Sample {
                second: stats.seconds(),
                megabytes,
                percent,
            });
            before = Some((id, seconds, now));
        }
        for _ in 0..25 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            sleep(Duration::from_millis(200));
        }
    }
}

/// Runs something for somebody, and notes why it ended if that was not the end of the run.
fn somebody<T: Send + 'static>(
    common: &Arc<Common>,
    who: &str,
    work: impl FnOnce(&Arc<Common>) -> Result<T> + Send + 'static,
) -> Result<thread::JoinHandle<Option<T>>> {
    let (common, who) = (Arc::clone(common), who.to_owned());
    let named = thread::Builder::new().name(who.clone());
    Ok(named.spawn(move || {
        let done = work(&common);
        done.inspect_err(|e| common.stats.note(format!("{who} stopped: {e}")))
            .ok()
    })?)
}

/// The first translator of each language takes new copies as well, at most nine of them.
fn takers(set_up: &SetUp) -> Vec<&(String, String, bool, Of)> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for one in &set_up.linguists {
        if !one.2 && !seen.contains(&&one.3) && out.len() < 9 {
            seen.push(&one.3);
            out.push(one);
        }
    }
    out
}

/// Everybody works. Gives what the linguists leave.
fn work(
    common: &Arc<Common>,
    set_up: &SetUp,
    o: &Options,
    running: &Arc<Mutex<Running>>,
) -> Result<Vec<Left>> {
    let copies = o.out.join("copies");
    let mut linguists = Vec::new();
    let mut others = Vec::new();
    for (seed, (size, user, reviews, of)) in (1..).zip(&set_up.linguists) {
        let folder = copies.join(user);
        fs::create_dir_all(&folder)?;
        let one = Linguist {
            common: Arc::clone(common),
            user: user.clone(),
            reviews: *reviews,
            size: size.clone(),
            of: of.clone(),
            file: folder.join("copy.omegaq"),
            seed,
        };
        let at_work = AtWork(Arc::clone(common));
        linguists.push(somebody(common, user, move |_| {
            Ok(one.begin()?.day(at_work)?)
        })?);
        // they come within a few seconds, and not all at once
        sleep(Duration::from_millis(150));
    }
    for (seed, (size, user, _, of)) in (100..).zip(takers(set_up)) {
        let (size, name, of) = (size.clone(), user.clone(), of.clone());
        let file = copies.join(user).join("later.omegaq");
        others.push(somebody(common, user, move |c| {
            people::takes_copies(c, &name, &of, &size, &file, seed)
        })?);
    }
    let all = set_up.projects.clone();
    others.push(somebody(common, MANAGERS[0], move |c| {
        people::watches(c, MANAGERS[0], &all)
    })?);
    let (all, folder) = (set_up.projects.clone(), copies.clone());
    let at_work = AtWork(Arc::clone(common));
    others.push(somebody(common, MANAGERS[1], move |c| {
        let _at_work = at_work;
        people::prepares(c, MANAGERS[1], &all, &folder)
    })?);
    let (all, folder) = (set_up.projects.clone(), copies);
    let at_work = AtWork(Arc::clone(common));
    others.push(somebody(common, MANAGERS[2], move |c| {
        let _at_work = at_work;
        people::updates(c, MANAGERS[2], &all, &folder)
    })?);
    if o.kill {
        let running = Arc::clone(running);
        others.push(somebody(common, "the plug", move |c| {
            sleep(c.length / 2);
            lock(&running).end()?;
            c.stats.note("the server was ended hard".into());
            sleep(Duration::from_secs(5));
            lock(&running).again()?;
            c.stats.note("the server runs again".into());
            Ok(())
        })?);
    }
    let out = linguists
        .into_iter()
        .filter_map(|t| t.join().ok().flatten())
        .collect();
    for t in others {
        let _ = t.join();
    }
    Ok(out)
}

/// The segments of a copy whose text is another one on the server, and how many were compared.
fn differ(
    one: &Left,
    projects: &mut HashMap<(i64, Language), HashMap<i64, Option<String>>>,
    folder: &Path,
) -> Result<(usize, usize)> {
    let of = &one.of;
    let key = (of.project, of.language.clone());
    if !projects.contains_key(&key) {
        let project = Project::open(&folder.join(format!("{}.omegaq", of.project)), "")?;
        let mut all = HashMap::new();
        for d in project.documents()? {
            for s in project.segments(d.id, &of.language)? {
                all.insert(s.id, s.translation.map(|t| t.chars().to_owned()));
            }
        }
        projects.insert(key.clone(), all);
    }
    let there = projects.get(&key).ok_or("no such project")?;
    let differ = one
        .texts
        .iter()
        .filter(|(id, text)| there.get(id) != Some(text))
        .count();
    Ok((one.texts.len(), differ))
}

pub fn run(data: &Data, o: &Options) -> Result<Outcome> {
    let folder = o.out.join("server");
    let given = omegaq_server::make_admin(&folder, "admin")?;
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let running = Running::start(&o.server, &folder, port)?;
    let place = Place {
        address: running.address(),
        authority: None,
    };
    let set_up = set_up(&place, &given, data, o)?;
    let running = Arc::new(Mutex::new(running));
    // a server that has just started, as after a night
    lock(&running).end()?;
    lock(&running).again()?;
    let everybody = set_up.people.len();
    say(&format!(
        "{everybody} people work for {} minutes...",
        o.minutes
    ));
    let length = Duration::from_secs_f64(o.minutes * 60.);
    let common = Arc::new(Common {
        place,
        password: PASSWORD.into(),
        stats: Stats::default(),
        end: Instant::now() + length,
        length,
        pace: o.pace,
        // and the two managers who change something
        at_work: AtomicUsize::new(set_up.linguists.len() + 2),
    });
    let stop = Arc::new(AtomicBool::new(false));
    let watching = {
        let (running, common, stop) =
            (Arc::clone(&running), Arc::clone(&common), Arc::clone(&stop));
        thread::spawn(move || watch(&running, &common.stats, &stop))
    };
    let linguists = work(&common, &set_up, o, &running)?;
    stop.store(true, Ordering::Relaxed);
    let _ = watching.join();
    say("Looking whether everything is there...");
    let unsent = linguists.iter().map(|l| l.unsent).sum();
    lock(&running).end()?;

    let projects = folder.join("projects");
    let mut lost = Vec::new();
    let mut all = 0;
    for p in &set_up.projects {
        let file = projects.join(format!("{}.omegaq", p.id));
        Project::open(&file, "")?.check()?;
        let there = check::texts(&file)?;
        let given = linguists
            .iter()
            .flat_map(|l| &l.given)
            .filter(|g| g.project == p.id);
        let given: Vec<_> = given.collect();
        all += given.len();
        let missing = check::missing(given, &there);
        lost.extend(
            missing
                .iter()
                .map(|g| format!("{}, segment {}, {}: {}", p.size, g.segment, g.who, g.text)),
        );
    }
    let (mut compared, mut others) = (0, 0);
    let mut kept = HashMap::new();
    for one in &linguists {
        let (n, odd) = differ(one, &mut kept, &projects)?;
        compared += n;
        others += odd;
    }
    let mut wrong = Vec::new();
    for file in fs::read_dir(folder.join("logs"))? {
        let text = fs::read_to_string(file?.path())?;
        wrong.extend(
            text.lines()
                .filter(|l| l.contains(" ! "))
                .map(str::to_owned),
        );
    }
    let missing_people = set_up.linguists.len() - linguists.len();
    let about = format!(
        "{everybody} people (3 of them manage) in {} projects and {} languages for {} minutes, about {} s for a segment; \
         {} entries in the TM of each language{}{}.{}",
        data.projects.len(),
        data.languages.len(),
        o.minutes,
        o.pace,
        data.master_tm.entries_per_language,
        if o.writes {
            ", which what is confirmed goes into"
        } else {
            ""
        },
        if o.kill {
            "; the server was ended hard in the middle"
        } else {
            ""
        },
        if missing_people > 0 {
            format!(" **{missing_people} people stopped early: see the notes.**")
        } else {
            String::new()
        }
    );
    let only_here = linguists.iter().map(|l| l.only_here).sum();
    let common = Arc::into_inner(common).ok_or("somebody is still working")?;
    Ok(Outcome {
        about,
        stats: common.stats,
        processors: thread::available_parallelism().map_or(1, usize::from),
        given: all,
        lost,
        compared,
        differ: others,
        unsent,
        only_here,
        wrong,
    })
}
