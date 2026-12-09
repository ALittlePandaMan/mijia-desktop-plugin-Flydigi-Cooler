use crate::{
    extensions::{Field, Method, Setting},
    package::{identifier, Kind, Model, Operation},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, net::IpAddr};
use url::{Host, Url};

pub const MAX_FRAME: usize = 2048;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LocalHttp {
    pub address_setting: String,
    pub channels: BTreeMap<String, Channel>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Channel {
    pub control: String,
    pub operation: Operation,
    pub method: Method,
    pub path: String,
    pub max_request: usize,
    pub max_response: usize,
}

impl LocalHttp {
    pub(crate) fn valid(&self, model: &Model, settings: &[Setting]) -> bool {
        settings.iter().any(|setting| {
            setting.id == self.address_setting
                && matches!(&setting.spec, Field::Text { default } if default.is_empty())
        }) && (1..=256).contains(&self.channels.len())
            && self.channels.iter().all(|(id, channel)| {
                identifier(id)
                    && channel.valid()
                    && model.controls.iter().any(|control| {
                        control.id == channel.control
                            && control.local_default.is_none()
                            && (control.kind != Kind::Reading
                                || channel.operation == Operation::Read)
                            && (control.kind != Kind::Action
                                || channel.operation == Operation::Write)
                    })
            })
    }
}

impl Channel {
    fn valid(&self) -> bool {
        self.path.len() <= 512
            && self.path.starts_with('/')
            && !self.path.starts_with("//")
            && self
                .path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/-_.~?=&".contains(&b))
            && !self
                .path
                .split('?')
                .next()
                .unwrap_or_default()
                .split('/')
                .any(|part| matches!(part, "." | ".."))
            && (1..=MAX_FRAME).contains(&self.max_response)
            && self.max_request <= MAX_FRAME
            && match (self.operation, self.method) {
                (Operation::Read, Method::GET) => self.max_request == 0,
                (Operation::Write, Method::POST) => self.max_request > 0,
                _ => false,
            }
    }
}

/// Only explicit private addresses. No DNS or proxy is involved in binding a LAN device.
pub fn origin(text: &str) -> Option<Url> {
    if text.len() > 512 || text.trim() != text || text.chars().any(char::is_control) {
        return None;
    }
    let url = Url::parse(text).ok()?;
    let ip = match url.host()? {
        Host::Ipv4(ip) => IpAddr::V4(ip),
        Host::Ipv6(ip) => IpAddr::V6(ip),
        Host::Domain(_) => return None,
    };
    let local = match ip {
        IpAddr::V4(ip) => ip.is_private(),
        IpAddr::V6(ip) => ip.is_unique_local(),
    };
    (local
        && matches!(url.scheme(), "http" | "https")
        && url.port() != Some(0)
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_an_explicit_private_origin() {
        for addr in [
            "http://192.168.1.9",
            "https://10.0.0.8:8443",
            "http://[fd01::42]:90",
        ] {
            assert!(origin(addr).is_some(), "{addr}");
        }
        for addr in [
            "http://localhost",
            "http://127.0.0.1",
            "http://[::1]",
            "http://[::ffff:127.0.0.1]",
            "http://169.254.169.254",
            "http://192.168.1.9/json",
            "http://127.1",
            "http://192.168.1.9#test",
            "http://user@192.168.1.9",
            "https://198.18.0.1",
        ] {
            assert!(origin(addr).is_none(), "{addr}");
        }
    }

    #[test]
    fn only_fixed_paths_and_explicit_write_requests_are_accepted() {
        let mut channel = Channel {
            control: "power".into(),
            operation: Operation::Read,
            method: Method::GET,
            path: "/json/state".into(),
            max_request: 0,
            max_response: 2048,
        };
        assert!(channel.valid());
        for path in [
            "//10.0.0.1/test",
            "/../path",
            "/%2e%2e",
            "/\\other",
            "/path#fragment",
        ] {
            channel.path = path.into();
            assert!(!channel.valid(), "{path}");
        }
        channel.path = "/json/state".into();
        channel.method = Method::POST;
        assert!(!channel.valid());
        channel.operation = Operation::Write;
        channel.max_request = 128;
        assert!(channel.valid());
    }
}
