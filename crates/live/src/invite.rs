use std::{fmt, net::SocketAddr};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use iroh::{EndpointAddr, EndpointId, RelayMode};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{Error, Result};

const PREFIX: &str = "forge://join/1/";
const MAX_ADDRESSES: usize = 8;
pub const MAX_INVITE_LEN: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Lan,
    Internet,
}

/// A bearer credential. Only call `expose` for explicit sharing.
#[derive(Clone)]
pub struct Invite {
    session: Uuid,
    pub(crate) secret: Uuid,
    pub(crate) addr: EndpointAddr,
}

impl fmt::Debug for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Invite([redacted])")
    }
}

#[derive(Serialize, Deserialize)]
struct Ticket {
    session: Uuid,
    secret: Uuid,
    host: [u8; 32],
    route: Route,
}

#[derive(Serialize, Deserialize)]
enum Route {
    Lan(Vec<SocketAddr>),
    Internet(String),
}

fn local(addr: &SocketAddr) -> bool {
    addr.port() >= 1024
        && match addr.ip() {
            std::net::IpAddr::V4(ip) => ip.is_private() || ip.is_loopback(),
            std::net::IpAddr::V6(ip) => ip.is_unique_local() || ip.is_loopback(),
        }
}

impl Invite {
    pub(crate) fn new(session: Uuid, mode: Mode, host: EndpointAddr) -> Result<Self> {
        let addr = EndpointAddr::new(host.id);
        let addr = match mode {
            Mode::Lan => {
                let mut ips: Vec<_> = host.ip_addrs().copied().filter(local).collect();
                // A machine with only public interface addresses can still host locally.
                if ips.is_empty() {
                    for ip in host.ip_addrs() {
                        let localhost = if ip.is_ipv4() {
                            std::net::Ipv4Addr::LOCALHOST.into()
                        } else {
                            std::net::Ipv6Addr::LOCALHOST.into()
                        };
                        ips.push(SocketAddr::new(localhost, ip.port()));
                    }
                }
                ips.sort_unstable();
                ips.dedup();
                let mut addr = addr;
                for ip in ips.into_iter().filter(local).take(MAX_ADDRESSES) {
                    addr = addr.with_ip_addr(ip);
                }
                if addr.is_empty() {
                    return Err(Error::Unavailable);
                }
                addr
            }
            Mode::Internet => {
                // Iroh negotiates direct paths after rendezvous. Keep IPs out of the invite.
                let defaults = RelayMode::Default.relay_map();
                let relay = host
                    .relay_urls()
                    .find(|url| defaults.contains(url))
                    .ok_or(Error::Unavailable)?;
                addr.with_relay_url(relay.clone())
            }
        };
        Ok(Self {
            session,
            secret: Uuid::new_v4(),
            addr,
        })
    }

    pub fn session(&self) -> Uuid {
        self.session
    }

    pub fn mode(&self) -> Mode {
        if self.addr.relay_urls().next().is_some() {
            Mode::Internet
        } else {
            Mode::Lan
        }
    }

    pub fn expose(&self) -> String {
        let route = match self.addr.relay_urls().next() {
            Some(url) => Route::Internet(url.to_string()),
            None => Route::Lan(self.addr.ip_addrs().copied().collect()),
        };
        let ticket = Ticket {
            session: self.session,
            secret: self.secret,
            host: *self.addr.id.as_bytes(),
            route,
        };
        let bytes = postcard::to_allocvec(&ticket).expect("fixed invite schema");
        format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes))
    }

    /// Parsing never starts a connection or resolves any addresses.
    pub fn parse(text: &str) -> Result<Self> {
        if text.len() > MAX_INVITE_LEN {
            return Err(Error::InvalidInvite);
        }
        let text = text.trim();
        let encoded = text.strip_prefix(PREFIX).ok_or(Error::InvalidInvite)?;
        let bytes = URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| Error::InvalidInvite)?;
        let Ticket {
            session,
            secret,
            host,
            route,
        } = postcard::from_bytes(&bytes).map_err(|_| Error::InvalidInvite)?;
        if session.is_nil() || secret.get_version_num() != 4 {
            return Err(Error::InvalidInvite);
        }
        let id = EndpointId::from_bytes(&host).map_err(|_| Error::InvalidInvite)?;
        if id.as_verifying_key().is_weak() {
            return Err(Error::InvalidInvite);
        }
        let mut addr = EndpointAddr::new(id);
        match route {
            Route::Lan(ips) => {
                if ips.is_empty() || ips.len() > MAX_ADDRESSES || !ips.iter().all(local) {
                    return Err(Error::InvalidInvite);
                }
                for ip in ips {
                    addr = addr.with_ip_addr(ip);
                }
            }
            Route::Internet(relay) => {
                // Select an existing production URL. Never parse a guest-supplied URL.
                let url = RelayMode::Default
                    .relay_map()
                    .urls::<Vec<_>>()
                    .into_iter()
                    .find(|url| url.as_str() == relay)
                    .ok_or(Error::InvalidInvite)?;
                addr = addr.with_relay_url(url);
            }
        }
        let invite = Self {
            session,
            secret,
            addr,
        };
        // Reject trailing data, duplicate addresses and noncanonical encodings.
        if invite.expose() != text {
            return Err(Error::InvalidInvite);
        }
        Ok(invite)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    fn ticket(route: Route) -> Ticket {
        Ticket {
            session: Uuid::new_v4(),
            secret: Uuid::new_v4(),
            host: *SecretKey::generate().public().as_bytes(),
            route,
        }
    }

    fn encoded(ticket: &Ticket) -> String {
        format!(
            "{PREFIX}{}",
            URL_SAFE_NO_PAD.encode(postcard::to_allocvec(ticket).unwrap())
        )
    }

    #[test]
    fn rejects_unsafe_or_ambiguous_routes_and_malformed_credentials() {
        let addr = "127.0.0.1:46000".parse().unwrap();
        for route in [
            Route::Lan(vec![]),
            Route::Lan(vec![addr; 2]),
            Route::Lan(vec!["127.0.0.1:80".parse().unwrap()]),
            Route::Lan(vec!["0.0.0.0:46000".parse().unwrap()]),
            Route::Lan(vec!["224.0.0.1:46000".parse().unwrap()]),
            Route::Lan(vec!["[::ffff:127.0.0.1]:46000".parse().unwrap()]),
            Route::Lan(vec!["169.254.169.254:46000".parse().unwrap()]),
            Route::Internet("https://localhost/".to_owned()),
        ] {
            assert_eq!(
                Invite::parse(&encoded(&ticket(route))).unwrap_err(),
                Error::InvalidInvite
            );
        }
        let mut data = ticket(Route::Lan(vec![addr]));
        let valid = encoded(&data);
        for invalid in [
            "".to_owned(),
            "x".repeat(MAX_INVITE_LEN + 1),
            valid.clone() + "AA",
            valid.replace("/1/", "/2/"),
        ] {
            assert!(Invite::parse(&invalid).is_err());
        }
        data.host = [0; 32];
        assert!(Invite::parse(&encoded(&data)).is_err());
        let mut data = ticket(Route::Lan(vec![addr]));
        data.secret = Uuid::nil();
        assert!(Invite::parse(&encoded(&data)).is_err());
    }

    #[test]
    fn internet_invite_round_trip_without_network_or_ip_addresses() {
        let session = Uuid::new_v4();
        let addr = EndpointAddr::new(SecretKey::generate().public())
            .with_ip_addr("192.168.1.2:46000".parse().unwrap())
            .with_relay_url(
                RelayMode::Default
                    .relay_map()
                    .urls::<Vec<_>>()
                    .pop()
                    .unwrap(),
            );
        let invite = Invite::new(session, Mode::Internet, addr).unwrap();
        let parsed = Invite::parse(&invite.expose()).unwrap();
        assert_eq!(parsed.session(), session);
        assert_eq!(parsed.mode(), Mode::Internet);
        assert_eq!(parsed.addr.ip_addrs().count(), 0);
        assert!(parsed.expose() == invite.expose());
        assert_eq!(format!("{parsed:?}"), "Invite([redacted])");
    }
}
