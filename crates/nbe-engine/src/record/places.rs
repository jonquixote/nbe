//! The places one stream goes to (v0.4.46 row 42): YouTube and Twitch at once,
//! or this Mac's own server alone.
//!
//! One encoder makes the stream; each place has a publisher of its own, with
//! its own queue and its own connection. A place that is slow, away, or
//! refuses the key is that place's trouble: the others are sent every picture
//! and every sound, on time. And one may be added, taken off, or given another
//! key while the stream runs, and the others notice nothing.

use std::net::IpAddr;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::rtmp::{parse_rtmp_url, spawn_publisher_with_envelope, PublisherHandle, PublisherState};
use crate::lock::LockExt;

/// Where a stream is to go. `url` holds a stream key: this type has no
/// `Debug`, and nothing logs it.
#[derive(Clone)]
pub struct StreamPlace {
    /// The control plane's name for it; empty for the one place of a stream
    /// that was given a `url`.
    pub id: String,
    pub url: String,
}

/// The most places one stream goes to. Each is the whole stream again on the
/// uplink: four at 6 Mbps are 25 Mbps.
pub const MAX_PLACES: usize = 4;

/// The one place of a stream started on an address the command gave: it stays
/// there, whatever is set after.
pub const OF_THE_COMMAND: &str = "";
/// The package's own address. With no place on it is the only one; with one on
/// it stays beside them when it is this Mac's own server, which shows the View
/// to a phone or a browser in the house.
pub const OF_THE_SHOW: &str = "show";

/// Where a stream goes: the places that are on, and the package's own address.
pub fn with_the_shows_own(mut on: Vec<StreamPlace>, of_the_show: Option<&str>) -> Vec<StreamPlace> {
    let own = of_the_show.map(str::trim).filter(|url| {
        parse_rtmp_url(url).is_ok_and(|u| is_this_mac(&u.host))
            && !on.iter().any(|p| p.url == **url)
    });
    if let Some(url) = own {
        on.push(StreamPlace {
            id: OF_THE_SHOW.into(),
            url: url.into(),
        });
    }
    on
}

/// By the address, and never by how a name begins: `127.example.com` is
/// someone else's.
pub fn is_this_mac(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// One place of a running stream.
pub struct Place {
    pub id: String,
    /// Its address, to know it again by. It has a key in it: never logged.
    url: String,
    publisher: PublisherHandle,
    /// Payloads it had no room for while it was live.
    missed: AtomicU64,
}

impl Place {
    fn open(place: &StreamPlace, envelope_bps: u64) -> Option<Arc<Self>> {
        let url = parse_rtmp_url(&place.url).ok()?;
        Some(Arc::new(Self {
            id: place.id.clone(),
            url: place.url.clone(),
            publisher: spawn_publisher_with_envelope(url, envelope_bps),
            missed: AtomicU64::new(0),
        }))
    }

    pub fn publisher(&self) -> &PublisherHandle {
        &self.publisher
    }

    pub fn is_live(&self) -> bool {
        self.publisher.publisher_state() == PublisherState::Live
    }

    pub fn missed(&self) -> u64 {
        self.missed.load(Ordering::SeqCst)
    }

    pub(super) fn missed_one(&self) {
        self.missed.fetch_add(1, Ordering::SeqCst);
    }
}

/// The places of a running stream, in the order given: a list that is changed
/// whole, so that whoever reads it has one or the other.
pub struct Places {
    now: Mutex<Arc<[Arc<Place>]>>,
    /// The most video the least of them takes; 0 for no limit. Set before
    /// `now`, whose change is what the stream thread sees.
    most_video_kbps: AtomicU32,
    envelope_bps: u64,
}

impl Places {
    /// A publisher for each place that can have one: its address parses, and
    /// there is a tokio runtime to run it on. `None` with none of them.
    pub fn open(places: &[StreamPlace], envelope_bps: u64) -> Option<Arc<Self>> {
        tokio::runtime::Handle::try_current().ok()?;
        let of = |p| Place::open(p, envelope_bps);
        let open: Arc<[_]> = places.iter().filter_map(of).collect();
        (!open.is_empty()).then(|| {
            Arc::new(Self {
                now: Mutex::new(open),
                most_video_kbps: AtomicU32::new(0),
                envelope_bps,
            })
        })
    }

    pub fn now(&self) -> Arc<[Arc<Place>]> {
        self.now.locked().clone()
    }

    /// The places from here on. One that is there already, at the same
    /// address, is not touched; one that is no longer there is let go of.
    pub fn change(&self, to: &[StreamPlace], most_video_kbps: Option<u32>) {
        let mut now = self.now.locked();
        let most = most_video_kbps.unwrap_or(0);
        self.most_video_kbps.store(most, Ordering::SeqCst);
        let same = |p: &StreamPlace, is: &Place| is.id == p.id && is.url == p.url;
        let next: Arc<[_]> = to
            .iter()
            .filter_map(|p| {
                let there = now.iter().find(|is| same(p, is)).cloned();
                there.or_else(|| Place::open(p, self.envelope_bps))
            })
            .collect();
        for gone in now
            .iter()
            .filter(|p| !next.iter().any(|n| Arc::ptr_eq(n, p)))
        {
            gone.publisher.shutdown_signal();
        }
        *now = next;
    }

    /// As last changed: what it was opened with is in the stream's parameters.
    pub fn most_video_kbps(&self) -> Option<u32> {
        Some(self.most_video_kbps.load(Ordering::SeqCst)).filter(|k| *k > 0)
    }

    /// The stream is live when it is live at any place the operator chose, and
    /// closed when it is closed at all of them. This Mac's own server beside
    /// them has no say: it is there when nobody else is.
    pub fn state(&self) -> PublisherState {
        let now = self.now();
        let chosen = now.iter().any(|p| p.id != OF_THE_SHOW);
        let any = |s| {
            now.iter()
                .filter(|p| !chosen || p.id != OF_THE_SHOW)
                .any(|p| p.publisher.publisher_state() == s)
        };
        if any(PublisherState::Live) {
            PublisherState::Live
        } else if any(PublisherState::Reconnecting) {
            PublisherState::Reconnecting
        } else {
            PublisherState::Closed
        }
    }

    /// What is taken and not yet sent, over all of them.
    pub fn buffered_bytes(&self) -> usize {
        let now = self.now();
        now.iter().map(|p| p.publisher.buffered_bytes()).sum()
    }

    /// `streamBufferMs`: the one that is furthest behind.
    pub fn buffer_ms(&self) -> f64 {
        let now = self.now();
        let each = now.iter().map(|p| p.publisher.buffer_ms());
        each.fold(0.0, f64::max)
    }

    pub fn shutdown_signal(&self) {
        for p in self.now().iter() {
            p.publisher.shutdown_signal();
        }
    }

    /// Close them all, together: one that is slow to close has the same
    /// `timeout` as one alone. True once every one is gone.
    pub async fn shutdown_and_wait(&self, timeout: Duration) -> bool {
        self.shutdown_signal();
        let until = Instant::now() + timeout;
        let mut all = true;
        for p in self.now().iter() {
            let left = until.saturating_duration_since(Instant::now());
            all &= p.publisher.shutdown_and_wait(left).await;
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beside(own: Option<&str>) -> Vec<(String, String)> {
        let on = vec![StreamPlace {
            id: "youtube".into(),
            url: "rtmps://a.example/live2/k".into(),
        }];
        let all = with_the_shows_own(on, own);
        all.into_iter().map(|p| (p.id, p.url)).collect()
    }

    /// A show can come from anyone. Its own address is fed beside the
    /// operator's places when that is this Mac, and never when it only looks
    /// like it.
    #[test]
    fn only_this_macs_own_server_stays_beside_the_places() {
        for here in [
            "rtmp://127.0.0.1:1935/live/show",
            "rtmp://localhost/live/show",
            " rtmp://LOCALHOST/live/show ",
            "rtmp://127.9.9.9/live/show",
        ] {
            let all = beside(Some(here));
            assert_eq!(all.len(), 2, "{here}");
            assert_eq!(
                all[1],
                (OF_THE_SHOW.to_string(), here.trim().to_string()),
                "after the operator's own"
            );
        }
        for elsewhere in [
            "rtmp://127.example.com/live/show",
            "rtmp://127.0.0.1.example.com/live/show",
            "rtmp://localhost.example.com/live/show",
            "rtmp://192.168.1.20/live/show",
            "rtmp://live.example.com/live/show",
            "not an address",
            "",
        ] {
            assert_eq!(beside(Some(elsewhere)).len(), 1, "{elsewhere}");
        }
        assert_eq!(beside(None).len(), 1);
        assert_eq!(
            beside(Some("rtmps://a.example/live2/k")).len(),
            1,
            "not twice to one place"
        );
    }

    /// A place given another key is dialled with it, and one switched off is
    /// let go, whoever still holds it; the place beside them is not touched.
    #[tokio::test]
    async fn another_key_is_another_connection_and_what_is_off_is_closed() {
        // Nobody listens there: each goes on trying until it is let go.
        let at = |id: &str, key: &str| StreamPlace {
            id: id.into(),
            url: format!("rtmp://127.0.0.1:1/live/{key}"),
        };
        let places = Places::open(&[at("a", "one"), at("b", "one"), at("c", "one")], 0)
            .expect("three places");
        let was = places.now();
        places.change(&[at("a", "two"), at("b", "one")], None);
        let now = places.now();
        let of = |p: &Arc<Place>| (p.id.clone(), p.url.clone());
        let two = |id: &str, key: &str| (id.to_string(), at(id, key).url);
        let there: Vec<_> = now.iter().map(of).collect();
        assert_eq!(there, [two("a", "two"), two("b", "one")]);
        assert!(!Arc::ptr_eq(&was[0], &now[0]), "dialled with the new key");
        assert!(Arc::ptr_eq(&was[1], &now[1]), "not dialled again");
        let closed = |p: &Arc<Place>| p.publisher.publisher_state() == PublisherState::Closed;
        let until = Instant::now() + Duration::from_secs(10);
        while !(closed(&was[0]) && closed(&was[2])) {
            assert!(
                Instant::now() < until,
                "the old key and the one off are let go"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!closed(&now[0]) && !closed(&now[1]));
        assert!(places.shutdown_and_wait(Duration::from_secs(10)).await);
    }
}
