// SPDX-License-Identifier: GPL-3.0-or-later
//! Signing in to services that have files (Google, Microsoft, Dropbox), for query sheets. The person does it in their
//! browser; what OmegaQ gets is kept in the computer's own store for passwords, and never in a project or in the
//! settings.

use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gpui_kit::{
    component::{Sizable as _, button::Button},
    *,
};
use omegaq_core::{Result, customer::customer, files::write_whole, queries::Service};
use omegaq_net::{Account, Client, SignIn, Who};

use crate::{
    editor::Editor,
    querywindow::For,
    terms::file_name,
    texts::{t, tw},
};

/// So long a person has for the pages in the browser.
const LONGEST: Duration = Duration::from_secs(600);
/// The store of Windows takes 2,560 bytes at once, and a key of Microsoft's can be longer.
const PIECE: usize = 2000;

/// The name of a service in files, and where the computer keeps the sign-in.
fn short(service: Service) -> &'static str {
    match service {
        Service::Google => "google",
        Service::Microsoft => "microsoft",
        Service::Dropbox => "dropbox",
        Service::Unknown => "unknown",
    }
}

fn store(service: Service, piece: usize) -> String {
    let mut name = short(service).to_owned();
    if let Some(customer) = customer() {
        name = format!("{}:{name}", customer.id);
    }
    if piece == 0 {
        format!("omegaq:{name}")
    } else {
        format!("omegaq:{name}:{piece}")
    }
}

/// What is kept, in pieces that the computer's store takes; the first one says how many there are.
fn pieces(kept: &[u8]) -> Vec<Vec<u8>> {
    let mut all: Vec<Vec<u8>> = kept.chunks(PIECE).map(<[u8]>::to_vec).collect();
    let n = u8::try_from(all.len()).unwrap_or(u8::MAX);
    if let Some(first) = all.first_mut() {
        first.insert(0, n);
    }
    all
}

/// Who is signed in at a service.
#[derive(Default)]
struct Seat {
    account: Option<Arc<Account>>,
    who: Who,
    /// It has been looked up what the computer keeps.
    looked: bool,
    looking: bool,
}

/// Who is signed in where.
#[derive(Default)]
pub struct Online {
    seats: HashMap<Service, Seat>,
    /// A browser is to come back; setting it stops waiting.
    waiting: Option<Arc<AtomicBool>>,
}

impl Online {
    pub fn account(&self, service: Service) -> Option<Arc<Account>> {
        self.seats.get(&service)?.account.clone()
    }

    /// Whether it is known if somebody has signed in another day.
    pub fn looked(&self, service: Service) -> bool {
        self.seats.get(&service).is_some_and(|s| s.looked)
    }

    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// Who is signed in, in words.
    pub fn who(&self, service: Service) -> String {
        let seat = self.seats.get(&service);
        let Some(seat) = seat.filter(|s| s.account.is_some()) else {
            return t("online.nobody");
        };
        match (seat.who.name.as_str(), seat.who.address.as_str()) {
            ("", "") => t("online.somebody"),
            ("", one) | (one, "") => one.to_owned(),
            (name, address) => tw("online.who", &[&name, &address]),
        }
    }
}

impl Editor {
    // ------------------------------------------------------------------ the registration of OmegaQ

    /// How OmegaQ is registered at a service: a company's own registration, or that of the program.
    pub fn client_of(&self, service: Service) -> Option<Client> {
        let name = format!("{}-client.json", short(service));
        let own = std::fs::read(self.library().root().join(&name)).ok();
        let own = own.and_then(|b| Client::read(&name, &b).ok());
        own.or_else(|| Client::built_in(service))
    }

    /// Takes a registration for everybody who uses this library.
    pub fn take_client(
        &mut self,
        service: Service,
        client: Result<Client>,
        cx: &mut Context<Self>,
    ) {
        let done = client.and_then(|c| {
            let json = serde_json::to_vec_pretty(&c).unwrap_or_default();
            let name = format!("{}-client.json", short(service));
            write_whole(&self.library().root().join(name), &json)
        });
        if self.tell(done, cx).is_some() {
            self.say(tw("online.client.done", &[&service.name()]), cx);
        }
    }

    /// Google gives a file for it.
    pub fn choose_google_client(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = |file: &Path| {
            let bytes = omegaq_core::formats::read_file(file)?;
            Client::read(&file_name(file), &bytes)
        };
        self.ask_files(
            t("online.client"),
            false,
            move |this, files, _, cx| {
                if let Some(file) = files.into_iter().next() {
                    this.take_client(Service::Google, read(&file), cx);
                }
            },
            window,
            cx,
        );
    }

    // ------------------------------------------------------------------ signing in

    /// Looks whether somebody has signed in another day.
    pub fn look_up_sign_in(&mut self, service: Service, cx: &mut Context<Self>) {
        let client = self.client_of(service);
        let seat = self.online.seats.entry(service).or_default();
        if seat.looked || seat.looking {
            return;
        }
        seat.looking = true;
        cx.spawn(async move |this, cx| {
            let read = async |piece: usize| {
                let one = cx.update(|cx| cx.read_credentials(&store(service, piece)));
                // a computer without such a store has nothing
                one.await.ok().flatten()
            };
            let mut kept = None;
            if let Some((address, mut first)) = read(0).await.filter(|(_, f)| !f.is_empty()) {
                // the version of 27 December kept it as it was
                let whole = first.starts_with(b"{");
                let n = if whole { 1 } else { first.remove(0) };
                for piece in 1..usize::from(n) {
                    first.extend(read(piece).await.map(|(_, more)| more).unwrap_or_default());
                }
                kept = Some((address, first));
            }
            this.update(cx, |this, cx| {
                let seat = this.online.seats.entry(service).or_default();
                (seat.looking, seat.looked) = (false, true);
                if seat.account.is_none()
                    && let (Some(client), Some((address, kept))) = (client, kept)
                    && let Some(account) = Account::from_kept(service, &client, &kept)
                {
                    seat.account = Some(Arc::new(account));
                    seat.who.address = address;
                }
                this.queries_after_sign_in(cx);
                this.fetch_known(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Keeps a sign-in in the computer's store; `told`: says so if that does not work.
    fn keep_sign_in(&self, service: Service, told: bool, cx: &mut Context<Self>) {
        let Some(seat) = self.online.seats.get(&service) else {
            return;
        };
        let Some(account) = &seat.account else {
            return;
        };
        let all = pieces(&account.keep()).into_iter().enumerate();
        let all: Vec<_> = all
            .map(|(i, p)| cx.write_credentials(&store(service, i), &seat.who.address, &p))
            .collect();
        cx.spawn(async move |this, cx| {
            let mut kept = true;
            for one in all {
                kept &= one.await.is_ok();
            }
            if !kept && told {
                this.update(cx, |this, cx| this.say(t("online.not_kept"), cx))
                    .ok();
            }
        })
        .detach();
    }

    /// A service may give a new key now and then, and the one that was kept ends some day.
    pub fn keep_renewed(&self, cx: &mut Context<Self>) {
        for (service, seat) in &self.online.seats {
            if seat.account.as_ref().is_some_and(|a| a.is_renewed()) {
                self.keep_sign_in(*service, false, cx);
            }
        }
    }

    /// Opens the page of a service in the browser, to sign in; at Google also to choose a file: with `only`, that one.
    /// `then` gets the ID of the file, if one was chosen.
    pub fn sign_in(
        &mut self,
        service: Service,
        only: Option<String>,
        then: impl FnOnce(&mut Self, Arc<Account>, Option<String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client_of(service) else {
            return self.say_bad(tw("online.no_client", &[&service.name()]), cx);
        };
        self.stop_sign_in(cx);
        let Some(sign_in) = self.tell(SignIn::begin(service, &client), cx) else {
            return;
        };
        let seat = self.online.seats.entry(service).or_default();
        let who = Some(seat.who.address.as_str()).filter(|a| !a.is_empty());
        cx.open_url(&sign_in.address(only.as_deref(), who));
        let stop = Arc::new(AtomicBool::new(false));
        self.online.waiting = Some(Arc::clone(&stop));
        let own = Arc::clone(&stop);
        let done = cx.background_executor().spawn(async move {
            let (account, picked) = sign_in.wait(LONGEST, &own)?;
            // only to show it
            let who = account.who().unwrap_or_default();
            Ok((account, picked, who))
        });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| {
                // another try has begun, or the person has stopped it
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                this.online.waiting = None;
                cx.notify();
                let Some((account, picked, who)) = this.tell(done, cx) else {
                    return;
                };
                let account = Arc::new(account);
                let seat = this.online.seats.entry(service).or_default();
                (seat.account, seat.who) = (Some(Arc::clone(&account)), who);
                seat.looked = true;
                this.keep_sign_in(service, true, cx);
                then(this, account, picked.into_iter().next().or(only), cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn stop_sign_in(&mut self, cx: &mut Context<Self>) {
        if let Some(waiting) = self.online.waiting.take() {
            waiting.store(true, Ordering::Relaxed);
            cx.notify();
        }
    }

    /// Forgets the sign-in on this computer.
    pub fn sign_out(&mut self, service: Service, cx: &mut Context<Self>) {
        self.stop_sign_in(cx);
        let seat = Seat {
            looked: true,
            ..Seat::default()
        };
        let old = self.online.seats.insert(service, seat);
        let kept = old.and_then(|s| s.account).map(|a| a.keep());
        let n = kept.map_or(1, |k| pieces(&k).len());
        let gone: Vec<_> = (0..n)
            .map(|i| cx.delete_credentials(&store(service, i)))
            .collect();
        cx.background_executor()
            .spawn(async move {
                for one in gone {
                    one.await.ok();
                }
            })
            .detach();
        self.queries_after_sign_in(cx);
        cx.notify();
    }

    /// The button for a project whose query sheet cannot be read before somebody signs in.
    pub fn sign_in_button(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.online.is_waiting() {
            return div()
                .flex()
                .items_center()
                .gap_2()
                .child(self.hint(t("online.waiting")))
                .child(self.stop_button(cx))
                .into_any_element();
        }
        let cloud = self.open.as_ref().and_then(|o| o.queries.cloud().cloned());
        let Some(cloud) = cloud else {
            return div().into_any_element();
        };
        let service = cloud.service;
        let button = Button::new("queries-sign-in").xsmall();
        if self.client_of(service).is_none() {
            // that window asks for the registration
            return button
                .label(t("online.set_up"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_query_window(For::Project, window, cx);
                }))
                .into_any_element();
        }
        button
            .label(t("online.sign_in"))
            .on_click(cx.listener(move |this, _, _, cx| {
                let only = (service == Service::Google).then(|| cloud.id.clone());
                let own = cloud.id.clone();
                let then = move |this: &mut Self, _, id: Option<String>, cx: &mut Context<Self>| {
                    if id.is_some_and(|id| id != own) {
                        this.say_bad(t("online.another"), cx);
                    }
                    this.queries_after_sign_in(cx);
                };
                this.sign_in(service, only, then, cx);
            }))
            .into_any_element()
    }

    pub fn stop_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("online-stop")
            .xsmall()
            .label(t("online.stop"))
            .on_click(cx.listener(|this, _, _, cx| this.stop_sign_in(cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::{PIECE, pieces};

    #[test]
    fn long_keys_are_kept_in_pieces() {
        for long in [1, PIECE, PIECE + 1, 3 * PIECE + 7] {
            let kept: Vec<u8> = (0..long)
                .map(|i| u8::try_from(i % 251).unwrap_or(0))
                .collect();
            let mut all = pieces(&kept);
            assert!(all.iter().all(|p| p.len() <= 2560));
            let n = all[0].remove(0);
            assert_eq!(usize::from(n), all.len());
            assert_eq!(all.concat(), kept);
        }
    }
}
