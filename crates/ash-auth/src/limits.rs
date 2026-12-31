//! How often somebody can try.

use crate::token;
use crate::user::{normal, shared};
use ash::{Map, Resource, Result, Value};
use std::net::IpAddr;
use std::time::Duration;

pub(crate) const PERIOD: Duration = Duration::from_secs(15 * 60);
const HOUR: Duration = Duration::from_secs(60 * 60);
/// From one address on the network, which can belong to a whole office.
const FROM_ONE_PLACE: u64 = 100;
/// For one account from everywhere. Higher than from one place, so that others can not easily lock somebody out.
const FOR_ONE_ACCOUNT: u64 = 100;

/// Counts a try to find out the password of an account.
pub(crate) fn password(resource: Resource, address: &Value, context: &Map, to: u64) -> Result<()> {
    let account = format!("{} {}", resource.name(), normal(address));
    if let Some(place) = place(context) {
        check("place", &place, FROM_ONE_PLACE, PERIOD)?;
        check("password", &format!("{account} {place}"), to, PERIOD)?;
        return check("account", &account, FOR_ONE_ACCOUNT.max(to), PERIOD);
    }
    check("password", &account, to, PERIOD)
}
/// Counts new accounts, so that one place can not try out which addresses have one.
pub(crate) fn register(context: &Map) -> Result<()> {
    place(context).map_or(Ok(()), |place| check("register", &place, 30, HOUR))
}
/// Counts mails with a token, so that nobody gets too many of them.
pub(crate) fn reset(resource: Resource, address: &Value, context: &Map) -> Result<()> {
    if let Some(place) = place(context) {
        check("reset-from", &place, 30, HOUR)?;
    }
    check("reset", &format!("{} {}", resource.name(), normal(address)), 5, HOUR)
}

/// Names and addresses are not in the store.
fn check(name: &str, whose: &str, to: u64, per: Duration) -> Result<()> {
    ash_limits::check(&format!("auth:{name}:{:.32}", token::hash(whose)), to, per)
}
/// One customer usually has a whole `/64` of IPv6 addresses.
fn place(context: &Map) -> Option<String> {
    let client = shared(context, "client_ip")?;
    Some(match client.parse::<IpAddr>().map(|ip| ip.to_canonical()) {
        Ok(IpAddr::V6(ip)) => format!("{:?}", &ip.segments()[..4]),
        Ok(ip) => ip.to_string(),
        Err(_) => client,
    })
}
