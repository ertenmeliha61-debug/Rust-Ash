//! Who makes a request: the address of the client, and the id of the request.

use crate::options::{ForwardedHeader, Options};
use axum::extract::ConnectInfo;
use axum::http::{Extensions, HeaderMap};
use serde::Deserialize;
use std::net::{IpAddr, SocketAddr};

/// `10.0.0.0/8`, or a single address.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Network {
    address: IpAddr,
    bits: u32,
}
impl Network {
    pub fn parse(text: &str) -> Option<Network> {
        let (address, bits) = match text.split_once('/') {
            Some((address, bits)) => (address, Some(bits.parse::<u32>().ok()?)),
            None => (text, None),
        };
        let address: IpAddr = address.trim().parse().ok()?;
        let most = if address.is_ipv4() { 32 } else { 128 };
        let bits = bits.unwrap_or(most);
        (bits <= most).then_some(Network { address, bits })
    }
    pub fn contains(&self, other: IpAddr) -> bool {
        match (self.address, other.to_canonical()) {
            (IpAddr::V4(own), IpAddr::V4(other)) => {
                let mask = u32::MAX.checked_shl(32 - self.bits).unwrap_or(0);
                own.to_bits() & mask == other.to_bits() & mask
            }
            (IpAddr::V6(own), IpAddr::V6(other)) => {
                let mask = u128::MAX.checked_shl(128 - self.bits).unwrap_or(0);
                own.to_bits() & mask == other.to_bits() & mask
            }
            _ => false,
        }
    }
}
impl<'de> Deserialize<'de> for Network {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let message = "it has to be an address like `10.0.0.7`, or a network like `10.0.0.0/8`";
        Network::parse(&text).ok_or_else(|| serde::de::Error::custom(message))
    }
}

pub(crate) struct Peer {
    /// Unknown when the server does not listen to a socket itself.
    pub client: Option<IpAddr>,
    /// Whether what the headers say about the client counts.
    pub is_trusted: bool,
}
pub(crate) fn peer(extensions: &Extensions, headers: &HeaderMap, options: &Options) -> Peer {
    let connected = extensions.get::<ConnectInfo<SocketAddr>>();
    let Some(peer) = connected.map(|ConnectInfo(address)| address.ip().to_canonical()) else {
        return Peer { client: None, is_trusted: false };
    };
    let is_proxy = |ip: IpAddr| options.trusted_proxies.iter().any(|proxy| proxy.contains(ip));
    if !is_proxy(peer) {
        return Peer { client: Some(peer), is_trusted: false };
    }
    // Each proxy adds who has asked it. What is in front of the first one that is unknown was made up by it.
    let mut client = peer;
    for ip in forwarded(headers, options.forwarded_header).into_iter().rev() {
        let Some(ip) = ip else { break };
        client = ip;
        if !is_proxy(ip) {
            break;
        }
    }
    Peer { client: Some(client), is_trusted: true }
}
/// The addresses that the header has. `None` for something that is no address.
fn forwarded(headers: &HeaderMap, header: ForwardedHeader) -> Vec<Option<IpAddr>> {
    let name = match header {
        ForwardedHeader::XForwardedFor => "x-forwarded-for",
        ForwardedHeader::Forwarded => "forwarded",
    };
    let lines = headers.get_all(name).iter().map(|line| line.to_str().unwrap_or_default());
    let entries = lines.flat_map(|line| line.split(','));
    let address = |entry: &str| match header {
        ForwardedHeader::XForwardedFor => parse_address(entry),
        ForwardedHeader::Forwarded => entry.split(';').find_map(|pair| {
            let (name, value) = pair.trim().split_once('=')?;
            name.eq_ignore_ascii_case("for").then(|| parse_address(value.trim_matches('"')))?
        }),
    };
    entries.map(address).collect()
}
/// `203.0.113.7`, `203.0.113.7:4711`, `2001:db8::1` or `[2001:db8::1]:4711`
fn parse_address(text: &str) -> Option<IpAddr> {
    let text = text.trim();
    let ip = text.parse().or_else(|_| text.parse::<SocketAddr>().map(|address| address.ip()));
    let ip = ip.or_else(|_| text.trim_matches(['[', ']']).parse());
    ip.ok().map(|ip| ip.to_canonical())
}

/// The id that a trusted proxy has given the request, or a new one.
pub(crate) fn request_id(headers: &HeaderMap, is_trusted: bool) -> String {
    let given = headers.get("x-request-id").filter(|_| is_trusted);
    let given = given.and_then(|id| id.to_str().ok());
    let is_fine = |id: &&str| {
        let is_part = |c: char| c.is_ascii_alphanumeric() || "-_.:".contains(c);
        (1..=128).contains(&id.len()) && id.chars().all(is_part)
    };
    given.filter(is_fine).map_or_else(|| uuid::Uuid::now_v7().to_string(), str::to_owned)
}
/// What is counted as one client. One customer usually has a whole `/64` of IPv6 addresses.
pub(crate) fn network_of(client: Option<IpAddr>) -> String {
    match client {
        Some(IpAddr::V6(ip)) => format!("{:?}", &ip.segments()[..4]),
        Some(ip) => ip.to_string(),
        None => "unknown".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn networks() {
        let contains = |network: &str, ip: &str| {
            Network::parse(network).unwrap().contains(ip.parse().unwrap())
        };
        assert!(contains("10.0.0.0/8", "10.255.0.1") && !contains("10.0.0.0/8", "11.0.0.1"));
        assert!(contains("0.0.0.0/0", "8.8.8.8") && contains("10.0.0.1", "::ffff:10.0.0.1"));
        assert!(contains("fd00::/8", "fd12::1") && !contains("fd00::/8", "10.0.0.1"));
        assert!(Network::parse("10.0.0.0/33").is_none() && Network::parse("proxy").is_none());
    }
}
