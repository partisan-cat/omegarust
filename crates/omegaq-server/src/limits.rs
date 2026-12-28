// SPDX-License-Identifier: GPL-3.0-or-later
//! How much of the server one name, one address or one account can take.

use std::{
    collections::HashMap,
    hash::Hash,
    net::IpAddr,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Wrong sign-ins are forgotten after this time.
const WINDOW: Duration = Duration::from_mins(10);
/// So many may be wrong from one address.
const FROM_ADDRESS: u32 = 30;
/// So many may be wrong with one name before the answers begin to wait.
const WITH_NAME: u32 = 5;
/// The longest that an answer waits. The account stays open for whoever has the password.
const LONGEST: u32 = 5;
/// The most names and addresses that are remembered.
const REMEMBERED: usize = 20_000;

/// The network that an address belongs to: with IPv6 one customer has a whole /64.
#[must_use]
pub fn network(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(a) => {
            let mut parts = a.segments();
            parts[4..].fill(0);
            IpAddr::V6(parts.into())
        }
        four => four,
    }
}

type Tries<K> = Mutex<HashMap<K, (u32, Instant)>>;

/// The sign-ins that were wrong.
#[derive(Default)]
pub struct SignIns {
    names: Tries<String>,
    addresses: Tries<IpAddr>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Counts one more, and says how many there were before it.
fn count<K: Eq + Hash>(tries: &Tries<K>, key: K) -> u32 {
    let mut tries = lock(tries);
    if tries.len() >= REMEMBERED {
        tries.retain(|_, (_, since)| since.elapsed() < WINDOW);
        if tries.len() >= REMEMBERED {
            tries.clear();
        }
    }
    let (n, since) = tries.entry(key).or_insert((0, Instant::now()));
    if since.elapsed() >= WINDOW {
        (*n, *since) = (0, Instant::now());
    }
    let before = *n;
    *n = n.saturating_add(1);
    before
}

impl SignIns {
    /// Before a password is looked at; it counts as wrong until [`Self::right`] says something else, so that many at
    /// once are many. `None`: no more from there for now. Otherwise how long the answer waits if it is wrong.
    pub fn attempt(&self, name: &str, address: IpAddr) -> Option<Duration> {
        if count(&self.addresses, network(address)) >= FROM_ADDRESS {
            return None;
        }
        let before = count(&self.names, name.to_owned());
        Some(Duration::from_secs(
            before.saturating_sub(WITH_NAME - 1).min(LONGEST).into(),
        ))
    }

    pub fn right(&self, name: &str, address: IpAddr) {
        lock(&self.names).remove(name);
        if let Some((n, _)) = lock(&self.addresses).get_mut(&network(address)) {
            *n = n.saturating_sub(1);
        }
    }
}

/// How many things each has at the same time.
pub struct Counted<K: Eq + Hash>(Arc<Mutex<HashMap<K, usize>>>);

impl<K: Eq + Hash> Default for Counted<K> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

/// One of them; it ends when this goes.
pub struct One<K: Eq + Hash>(Arc<Mutex<HashMap<K, usize>>>, K);

impl<K: Eq + Hash + Clone> Counted<K> {
    /// One more, if there are not `most` already.
    #[must_use]
    pub fn one(&self, key: K, most: usize) -> Option<One<K>> {
        let mut all = lock(&self.0);
        let n = all.entry(key.clone()).or_default();
        if *n >= most {
            return None;
        }
        *n += 1;
        Some(One(Arc::clone(&self.0), key))
    }
}

impl<K: Eq + Hash> Drop for One<K> {
    fn drop(&mut self) {
        let mut all = lock(&self.0);
        if let Some(n) = all.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                all.remove(&self.1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::time::Duration;

    use super::{Counted, FROM_ADDRESS, SignIns, network};

    #[test]
    fn a_name_waits_and_an_address_ends() {
        let s = SignIns::default();
        let (here, there) = ("10.0.0.1".parse().unwrap(), "10.0.0.2".parse().unwrap());
        let waits: Vec<u64> = (0..7)
            .map(|_| s.attempt("ana", here).unwrap().as_secs())
            .collect();
        assert_eq!(waits, [0, 0, 0, 0, 0, 1, 2]);
        s.right("ana", here);
        assert_eq!(s.attempt("ana", here), Some(Duration::ZERO));
        for i in 0..FROM_ADDRESS {
            let _ = s.attempt(&i.to_string(), here);
        }
        assert_eq!(s.attempt("ana", here), None);
        assert!(
            s.attempt("ana", there).is_some(),
            "ana can still sign in elsewhere"
        );
    }

    #[test]
    fn one_customer_is_one_address() {
        let a = |s: &str| network(s.parse().unwrap());
        assert_eq!(a("2001:db8::1"), a("2001:db8::ffff:1"));
        assert_ne!(a("2001:db8::1"), a("2001:db8:0:1::1"));
        assert_eq!(a("::ffff:10.0.0.1"), a("10.0.0.1"));
    }

    #[test]
    fn what_has_ended_counts_no_more() {
        let c = Counted::default();
        let one = c.one("a", 2);
        let two = c.one("a", 2);
        assert!(one.is_some() && two.is_some() && c.one("a", 2).is_none());
        drop(one);
        assert!(c.one("a", 2).is_some());
    }
}
