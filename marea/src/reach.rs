//! Finds an address of TIDAL's picture servers that answers from this network.
//!
//! Those servers are many, and a name is answered with a single address that changes every
//! minute. On some networks one of them never accepts a connection: whoever insists on it waits
//! until giving up, with a perfectly good one a question away. So every name server of the system
//! is asked, whatever they answer is tried at once, and the first to accept is used. What worked
//! before is kept for when the names lead only to one that does not.

use futures_util::{StreamExt, stream::FuturesUnordered};
use hickory_resolver::{
    TokioResolver,
    config::{LookupIpStrategy, ResolverConfig},
    net::runtime::TokioRuntimeProvider,
    system_conf::read_system_conf,
};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::{
    collections::{HashMap, HashSet},
    future::Future,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::{net::TcpStream, time};

use crate::covers;

/// What the names say now goes this far ahead of what worked before.
const AHEAD: Duration = Duration::from_millis(250);
/// How often the names are asked for again while nothing accepts.
const ROUND: Duration = Duration::from_millis(1500);
/// All of it takes less than connecting is given: see `api::http_builder`.
const PATIENCE: Duration = Duration::from_secs(8);
/// An address that has just accepted is not tried again.
const FRESH: Duration = Duration::from_secs(30);
/// Addresses kept for each name, and for how long.
const KEPT: usize = 3;
const OLD: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Name servers asked at most.
const SERVERS: usize = 4;

/// The last address that accepted, and when.
type Last = Arc<tokio::sync::Mutex<Option<(IpAddr, Instant)>>>;

#[derive(Clone, Default)]
pub struct Reach {
    lasts: Arc<Mutex<HashMap<String, Last>>>,
}

impl Resolve for Reach {
    fn resolve(&self, name: Name) -> Resolving {
        let name = name.as_str().to_ascii_lowercase();
        let this = self.clone();
        Box::pin(async move {
            // Anything else is a proxy, which may not even listen on this port.
            if !covers::is_tidals_host(&name) {
                let found: Vec<_> = tokio::net::lookup_host((name, 0)).await?.collect();
                return Ok(Box::new(found.into_iter()) as Addrs);
            }
            let found = this.find(&name).await?;
            let found = found.into_iter().map(|ip| SocketAddr::new(ip, 0));
            Ok(Box::new(found) as Addrs)
        })
    }
}

impl Reach {
    async fn find(&self, name: &str) -> std::io::Result<Vec<IpAddr>> {
        let last = {
            let mut lasts = self.lasts.lock().expect("nothing panics with it");
            lasts.entry(name.to_owned()).or_default().clone()
        };
        // Pictures come many at once: the first one looks for all.
        let mut last = last.lock().await;
        if let Some((ip, at)) = *last
            && at.elapsed() < FRESH
        {
            return Ok(vec![ip]);
        }
        let kept = kept(name).await;
        let servers = servers();
        let ask = |server: usize| async move {
            match servers[server].lookup_ip(name).await {
                Ok(found) => found.iter().collect(),
                Err(err) => {
                    log::debug!("a name server does not tell {name}: {err}");
                    Vec::new()
                }
            }
        };
        let connect = |ip| async move { TcpStream::connect((ip, 443)).await.is_ok() };
        let (first, told) = race(servers.len(), ask, &kept, connect).await;
        if let Some(ip) = first {
            log::debug!("{name} answers at {ip}");
            *last = Some((ip, Instant::now()));
            keep(name, ip, kept).await;
            return Ok(vec![ip]);
        }
        log::info!("no address of {name} accepts a connection: {told:?}");
        if !told.is_empty() {
            return Ok(told);
        }
        let found = tokio::net::lookup_host((name, 0)).await?;
        Ok(found.map(|address| address.ip()).collect())
    }
}

/// The first address that accepts a connection, and all that the name servers told.
async fn race<A, C>(
    servers: usize,
    ask: impl Fn(usize) -> A,
    kept: &[IpAddr],
    connect: impl Fn(IpAddr) -> C,
) -> (Option<IpAddr>, Vec<IpAddr>)
where
    A: Future<Output = Vec<IpAddr>>,
    C: Future<Output = bool>,
{
    let attempt = |ip| {
        let accepted = connect(ip);
        async move { (ip, accepted.await) }
    };
    let mut told = Vec::new();
    let mut trying = HashSet::new();
    let mut asked = FuturesUnordered::new();
    let mut tried = FuturesUnordered::new();
    let mut rounds = time::interval(ROUND);
    let until = time::sleep(PATIENCE);
    let ahead = time::sleep(AHEAD);
    tokio::pin!(until, ahead);
    let mut waiting = true;
    loop {
        tokio::select! {
            _ = rounds.tick() => asked.extend((0..servers).map(&ask)),
            Some(found) = asked.next() => {
                for ip in found {
                    if !told.contains(&ip) {
                        told.push(ip);
                    }
                    if trying.insert(ip) {
                        tried.push(attempt(ip));
                    }
                }
            }
            () = &mut ahead, if waiting => {
                waiting = false;
                for ip in kept {
                    if trying.insert(*ip) {
                        tried.push(attempt(*ip));
                    }
                }
            }
            Some((ip, accepted)) = tried.next() => {
                if accepted {
                    return (Some(ip), told);
                }
                // Refused: it may be tried again if it is told again.
                trying.remove(&ip);
            }
            () = &mut until => return (None, told),
        }
    }
}

/// One resolver for each name server of the system, so that each gives its own answer.
fn servers() -> &'static [TokioResolver] {
    static SERVERS_OF_THE_SYSTEM: OnceLock<Vec<TokioResolver>> = OnceLock::new();
    SERVERS_OF_THE_SYSTEM.get_or_init(|| {
        let (config, options) = match read_system_conf() {
            Ok(found) => found,
            Err(err) => {
                log::info!("could not read the name servers of the system: {err}");
                return Vec::new();
            }
        };
        let mut seen = HashSet::new();
        let each = config.name_servers().iter().filter(|s| seen.insert(s.ip));
        each.take(SERVERS)
            .filter_map(|server| {
                let one = ResolverConfig::from_name_servers(vec![server.clone()]);
                let provider = TokioRuntimeProvider::default();
                let mut builder = TokioResolver::builder_with_config(one, provider);
                *builder.options_mut() = options.clone();
                let options = builder.options_mut();
                // Asking again has to be able to give something else.
                options.cache_size = 0;
                options.ip_strategy = LookupIpStrategy::Ipv6AndIpv4;
                builder.build().ok()
            })
            .collect()
    })
}

fn file(name: &str) -> PathBuf {
    glib::user_cache_dir()
        .join("swell-player")
        .join("addresses")
        .join(name)
}

/// The addresses that worked before, the latest first.
async fn kept(name: &str) -> Vec<IpAddr> {
    let path = file(name);
    let age = tokio::fs::metadata(&path).await.and_then(|m| m.modified());
    if !age.is_ok_and(|at| at.elapsed().unwrap_or_default() < OLD) {
        return Vec::new();
    }
    let text = tokio::fs::read_to_string(path).await.unwrap_or_default();
    let addresses = text.lines().filter_map(|line| line.parse().ok());
    addresses.take(KEPT).collect()
}

async fn keep(name: &str, ip: IpAddr, mut kept: Vec<IpAddr>) {
    kept.retain(|other| *other != ip);
    kept.insert(0, ip);
    kept.truncate(KEPT);
    let text: String = kept.iter().map(|ip| format!("{ip}\n")).collect();
    if let Err(err) = covers::store(&file(name), text.as_bytes()).await {
        log::debug!("could not keep an address: {err:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, future::pending};

    const DEAD: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 1));
    const GOOD: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 2));

    /// Never answers at one address, like a server that drops what it gets.
    async fn connect(ip: IpAddr) -> bool {
        match ip {
            GOOD => true,
            _ => pending().await,
        }
    }

    #[tokio::test]
    async fn another_name_server_knows_a_better_address() {
        let ask = |server| async move { vec![[DEAD, GOOD][server]] };
        let (first, _) = race(2, ask, &[], connect).await;
        assert_eq!(first, Some(GOOD));
    }

    #[tokio::test]
    async fn what_worked_before_stands_in_for_a_dead_address() {
        let begun = Instant::now();
        let (first, told) = race(1, |_| async { vec![DEAD] }, &[GOOD], connect).await;
        assert_eq!((first, told), (Some(GOOD), vec![DEAD]));
        assert!(begun.elapsed() < ROUND);
    }

    #[tokio::test]
    async fn the_names_are_asked_for_again() {
        let times = Cell::new(0);
        let ask = |_| {
            times.set(times.get() + 1);
            let found = if times.get() > 1 { GOOD } else { DEAD };
            async move { vec![found] }
        };
        let (first, _) = race(1, ask, &[], connect).await;
        assert_eq!((first, times.get()), (Some(GOOD), 2));
    }

    #[tokio::test]
    async fn a_dead_name_server_holds_nobody_up() {
        let ask = |server| async move {
            match server {
                0 => pending().await,
                _ => vec![GOOD],
            }
        };
        let begun = Instant::now();
        assert_eq!(race(2, ask, &[], connect).await.0, Some(GOOD));
        assert!(begun.elapsed() < AHEAD);
    }
}
