// SPDX-License-Identifier: GPL-3.0-or-later
//! LanguageTool: a program that runs on this computer, or a server of the same company. Its public server is refused:
//! it does not take texts from programs like this one, and clients' texts have no business there.

use std::{
    collections::HashMap,
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use omegaq_core::{
    Error, Language, Result, Text,
    grammar::{Problem, answer, code_for, question},
};

/// So many translations are looked at at the same time.
const TOGETHER: usize = 4;
/// So long it may take to start: it reads its rules first.
const START: Duration = Duration::from_secs(40);
/// The answers are kept, so many of them.
const KEPT: usize = 20_000;

/// A server that answers.
#[derive(Debug)]
pub struct LanguageTool {
    /// `http://localhost:8081/v2`
    base: String,
    agent: ureq::Agent,
    languages: Vec<String>,
    /// The answers, by the language, whether spelling was asked for, and the translation.
    kept: Mutex<HashMap<(String, bool, String), Vec<Problem>>>,
}

/// The languages of a translation, as the server calls them.
#[derive(Clone, Debug)]
pub struct Known {
    code: String,
    mother: Option<String>,
    spelling: bool,
}

/// The address without what people add to it.
fn base_of(address: &str) -> Result<String> {
    let mut rest = address.trim().trim_end_matches('/');
    for end in ["/check", "/languages", "/v2", "/"] {
        rest = rest.strip_suffix(end).unwrap_or(rest);
    }
    if rest.is_empty() {
        return Err(Error::new("grammar.nowhere", &[]));
    }
    let lower = rest.to_lowercase();
    if [
        "languagetool.org",
        "languagetoolplus.com",
        "languagetool.com",
    ]
    .iter()
    .any(|s| lower.contains(s))
    {
        return Err(Error::new("grammar.public", &[]));
    }
    if lower.starts_with("https:") {
        return Err(Error::new("grammar.https", &[]));
    }
    let rest = rest.strip_prefix("http://").unwrap_or(rest);
    if rest.is_empty() || rest.contains(['/', '?', '#', '@', ' ']) {
        return Err(Error::new("grammar.address", &[&address.trim()]));
    }
    Ok(format!("http://{rest}/v2"))
}

impl LanguageTool {
    /// Asks a server which languages it knows.
    ///
    /// # Errors
    /// When the address is not one, or nobody answers there.
    pub fn connect(address: &str) -> Result<Self> {
        let base = base_of(address)?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .timeout_connect(Some(Duration::from_secs(5)))
            // an answer from somewhere else is not the one that was asked for
            .max_redirects(0)
            // what a proxy would be for is not on this computer or in this network
            .proxy(None)
            .build()
            .into();
        let nobody = |e: &dyn std::fmt::Display| Error::new("grammar.nobody", &[&base, &e]);
        let mut got = agent
            .get(format!("{base}/languages"))
            .call()
            .map_err(|e| nobody(&e))?;
        let json = got.body_mut().read_to_string().map_err(|e| nobody(&e))?;
        let all: Vec<HashMap<String, serde_json::Value>> =
            serde_json::from_str(&json).map_err(|_| Error::new("grammar.answer", &[]))?;
        let codes = all.iter().filter_map(|l| {
            let of = |key: &str| Some(l.get(key)?.as_str()?.to_owned());
            of("longCode").or_else(|| of("code"))
        });
        let languages: Vec<String> = codes.collect();
        if languages.is_empty() {
            return Err(Error::new("grammar.answer", &[]));
        }
        Ok(Self {
            languages,
            agent,
            base,
            kept: Mutex::default(),
        })
    }

    /// How many languages it knows.
    #[must_use]
    pub fn languages(&self) -> usize {
        self.languages.len()
    }

    /// `None` when it does not know the language. `spelling`: it looks for words that it does not know, too.
    #[must_use]
    pub fn knows(&self, source: &Language, target: &Language, spelling: bool) -> Option<Known> {
        Some(Known {
            code: code_for(target, &self.languages)?,
            mother: code_for(source, &self.languages),
            spelling,
        })
    }

    /// What it says about a translation.
    ///
    /// # Errors
    /// When there is no answer.
    pub fn check(&self, target: &Text, language: &Known) -> Result<Vec<Problem>> {
        if !target.chars().contains(char::is_alphabetic) {
            return Ok(Vec::new());
        }
        let key = (language.code.clone(), language.spelling, target.spelled());
        let kept = || self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = kept().get(&key) {
            return Ok(known.clone());
        }
        let form = question(
            target,
            &language.code,
            language.mother.as_deref(),
            language.spelling,
        );
        let nobody = |e: &dyn std::fmt::Display| Error::new("grammar.nobody", &[&self.base, &e]);
        let mut got = self
            .agent
            .post(format!("{}/check", self.base))
            .send_form(form)
            .map_err(|e| nobody(&e))?;
        let json = got.body_mut().read_to_string().map_err(|e| nobody(&e))?;
        let problems = answer(&json, target, language.spelling)?;
        let mut kept = kept();
        if kept.len() >= KEPT {
            kept.clear();
        }
        kept.insert(key, problems.clone());
        Ok(problems)
    }

    /// The same for several translations at the same time, in their order. After an error it stops.
    ///
    /// # Errors
    /// When there is no answer to one of them.
    pub fn check_all(&self, targets: &[&Text], language: &Known) -> Result<Vec<Vec<Problem>>> {
        let next = AtomicUsize::new(0);
        let out: Vec<Mutex<Vec<Problem>>> = targets.iter().map(|_| Mutex::default()).collect();
        let wrong: Mutex<Option<Error>> = Mutex::default();
        let lock = || wrong.lock().unwrap_or_else(PoisonError::into_inner);
        std::thread::scope(|scope| {
            for _ in 0..TOGETHER.min(targets.len()) {
                scope.spawn(|| {
                    while lock().is_none() {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some(target) = targets.get(at) else {
                            break;
                        };
                        match self.check(target, language) {
                            Ok(found) => {
                                *out[at].lock().unwrap_or_else(PoisonError::into_inner) = found;
                            }
                            Err(e) => *lock() = Some(e),
                        }
                    }
                });
            }
        });
        match wrong.into_inner().unwrap_or_else(PoisonError::into_inner) {
            Some(e) => Err(e),
            None => Ok(out
                .into_iter()
                .map(|m| m.into_inner().unwrap_or_else(PoisonError::into_inner))
                .collect()),
        }
    }
}

/// LanguageTool started by OmegaQ, on this computer. It ends with this, or when somebody says so, also while it starts.
#[derive(Debug, Default)]
pub struct Program {
    child: Mutex<Option<Child>>,
    stopped: AtomicBool,
}

/// The programs that could be Java, the likeliest first.
fn javas() -> Vec<PathBuf> {
    let name = if cfg!(windows) { "java.exe" } else { "java" };
    let home = std::env::var_os("JAVA_HOME").map(|h| Path::new(&h).join("bin").join(name));
    home.into_iter()
        .filter(|j| j.is_file())
        .chain([PathBuf::from(name)])
        .collect()
}

/// How `java` is told to start it.
fn command(java: &Path, jar: &Path, port: u16) -> Command {
    let mut command = Command::new(java);
    // from Java 24 on it does not read LanguageTool's own files without these
    let limits = [
        "maxGeneralEntitySizeLimit",
        "totalEntitySizeLimit",
        "entityExpansionLimit",
        "maxParameterEntitySizeLimit",
        "elementAttributeLimit",
        "maxElementDepth",
    ];
    command
        .args(["-Xms128m", "-Xmx768m"])
        .args(limits.map(|limit| format!("-Djdk.xml.{limit}=0")))
        .arg("-cp")
        .arg(jar)
        .args(["org.languagetool.server.HTTPServer", "--port"])
        .arg(port.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(folder) = jar.parent() {
        command.current_dir(folder);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        /// No black window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

impl Program {
    fn child(&self) -> MutexGuard<'_, Option<Child>> {
        self.child.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts `languagetool-server.jar`, and waits until it answers. Only this computer can talk to it.
    ///
    /// # Errors
    /// When there is no Java, or it does not start.
    pub fn start(&self, jar: &Path) -> Result<LanguageTool> {
        if !jar.is_file() {
            return Err(Error::new("grammar.file", &[&jar.display()]));
        }
        // one that nobody uses now
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
            .local_addr()?
            .port();
        let mut last: Option<Error> = None;
        for java in javas() {
            match command(&java, jar, port).spawn() {
                Ok(child) => {
                    *self.child() = Some(child);
                    match self.wait(port) {
                        // this Java may be too old: another one may do
                        Err(e) if e.key == "grammar.ended" => last = Some(e),
                        other => return other,
                    }
                }
                Err(e) if last.is_none() => last = Some(Error::new("grammar.java", &[&e])),
                Err(_) => {}
            }
        }
        Err(last.unwrap_or_else(|| Error::new("grammar.java", &[&""])))
    }

    fn wait(&self, port: u16) -> Result<LanguageTool> {
        let begun = Instant::now();
        let address = format!("127.0.0.1:{port}");
        loop {
            let ended = match self.child().as_mut() {
                Some(child) => child.try_wait().ok().flatten().map(|s| s.to_string()),
                None => Some(String::new()),
            };
            if self.stopped.load(Ordering::Relaxed) {
                self.stop();
                return Err(Error::new("grammar.stopped", &[]));
            }
            if let Some(status) = ended {
                return Err(Error::new("grammar.ended", &[&status]));
            }
            match LanguageTool::connect(&address) {
                Ok(tool) => return Ok(tool),
                Err(e) if begun.elapsed() > START => {
                    self.stop();
                    return Err(e);
                }
                Err(_) => std::thread::sleep(Duration::from_millis(250)),
            }
        }
    }

    /// Ends it, for good.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        if let Some(mut child) = self.child().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};

    use super::*;

    #[test]
    fn addresses() {
        for ok in [
            "http://localhost:8081",
            "localhost:8081/",
            " http://localhost:8081/v2/check ",
            "http://localhost:8081/v2",
        ] {
            assert_eq!(base_of(ok).unwrap(), "http://localhost:8081/v2", "{ok}");
        }
        for (wrong, key) in [
            ("https://api.languagetool.org/v2/check", "grammar.public"),
            ("https://lt.example.com", "grammar.https"),
            ("http://a/b", "grammar.address"),
            (" ", "grammar.nowhere"),
        ] {
            assert_eq!(base_of(wrong).unwrap_err().key, key, "{wrong}");
        }
    }

    /// A server that knows Spanish and always finds the first letter; it counts the questions.
    fn server() -> (String, std::sync::Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let count = std::sync::Arc::new(AtomicUsize::new(0));
        let counted = std::sync::Arc::clone(&count);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let counted = std::sync::Arc::clone(&counted);
                std::thread::spawn(move || {
                    let mut stream = BufReader::new(stream.unwrap());
                    loop {
                        let mut first = String::new();
                        if stream.read_line(&mut first).unwrap_or(0) == 0 {
                            return;
                        }
                        let mut long = 0;
                        loop {
                            let mut line = String::new();
                            stream.read_line(&mut line).unwrap();
                            let line = line.trim().to_lowercase();
                            if let Some(n) = line.strip_prefix("content-length:") {
                                long = n.trim().parse().unwrap();
                            }
                            if line.is_empty() {
                                break;
                            }
                        }
                        let mut body = vec![0; long];
                        stream.read_exact(&mut body).unwrap();
                        let body = String::from_utf8(body).unwrap();
                        let json = if first.starts_with("GET /v2/languages") {
                            r#"[{"name":"Spanish","code":"es","longCode":"es"}]"#
                        } else {
                            assert!(first.starts_with("POST /v2/check"));
                            assert!(body.contains("language=es") && body.contains("annotation"));
                            counted.fetch_add(1, Ordering::Relaxed);
                            r#"{"matches":[{"message":"M","offset":0,"length":1,"rule":{"id":"R"}}]}"#
                        };
                        let answer = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{json}",
                            json.len()
                        );
                        stream.get_mut().write_all(answer.as_bytes()).unwrap();
                    }
                });
            }
        });
        (address, count)
    }

    #[test]
    fn questions_and_answers() {
        let (address, count) = server();
        let tool = LanguageTool::connect(&address).unwrap();
        assert_eq!(tool.languages(), 1);
        let (en, es) = ("en".parse().unwrap(), "es-AR".parse().unwrap());
        assert!(tool.knows(&es, &en, false).is_none());
        let known = tool.knows(&en, &es, false).unwrap();
        let texts: Vec<Text> = ["uno", "dos", "uno", "", "3 %"].map(Text::from).into();
        let targets: Vec<&Text> = texts.iter().collect();
        let all = tool.check_all(&targets, &known).unwrap();
        let found: Vec<usize> = all.iter().map(Vec::len).collect();
        assert_eq!(found, [1, 1, 1, 0, 0]);
        assert_eq!(all[1][0].range, 0..1);
        let before = count.load(Ordering::Relaxed);
        // known answers are not asked for again
        tool.check_all(&targets, &known).unwrap();
        assert_eq!(count.load(Ordering::Relaxed), before);
    }

    #[test]
    fn nobody_is_there() {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let e = LanguageTool::connect(&format!("127.0.0.1:{port}")).unwrap_err();
        assert_eq!(e.key, "grammar.nobody");
        assert!(Program::default().start(Path::new("none.jar")).is_err());
    }
}
