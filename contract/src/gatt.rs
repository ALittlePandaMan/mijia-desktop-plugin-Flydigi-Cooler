use crate::package::{identifier, label, Operation};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_FRAME: usize = 512;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Gatt {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub paired_only: bool,
    pub service_uuid: String,
    pub channels: Vec<Channel>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GattDirection {
    Read,
    WriteWithResponse,
    WriteWithoutResponse,
    Notify,
}

fn standard_input_characteristic(uuid: &str) -> bool {
    const SUFFIX: &str = "-0000-1000-8000-00805f9b34fb";
    matches!(
        uuid.strip_suffix(SUFFIX),
        Some(
            "00002a22"
                | "00002a32"
                | "00002a33"
                | "00002a4a"
                | "00002a4b"
                | "00002a4c"
                | "00002a4d"
                | "00002a4e"
        )
    )
}

impl GattDirection {
    pub fn sends(self) -> bool {
        matches!(self, Self::WriteWithResponse | Self::WriteWithoutResponse)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Channel {
    pub id: String,
    pub characteristic_uuid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_uuid: Option<String>,
    pub direction: GattDirection,
    pub max_length: usize,
    pub operations: Vec<Operation>,
    #[serde(default)]
    pub prefix: Vec<u8>,
}

pub fn valid_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
            }
        })
}

impl Gatt {
    pub fn matches(&self, name: &str, paired: bool) -> bool {
        (!self.paired_only || paired)
            && self
                .name
                .as_ref()
                .is_none_or(|expected| name.eq_ignore_ascii_case(expected))
    }

    pub fn writes(&self) -> bool {
        self.channels
            .iter()
            .any(|channel| channel.direction.sends())
    }

    pub(crate) fn valid(&self) -> bool {
        let mut ids = HashSet::new();
        fn allowed_service(uuid: &str) -> bool {
            valid_uuid(uuid) && uuid != "00001812-0000-1000-8000-00805f9b34fb"
        }
        allowed_service(&self.service_uuid)
            && self.name.as_ref().is_none_or(|name| label(name, 120))
            && (1..=48).contains(&self.channels.len())
            && self.channels.iter().all(|channel| {
                identifier(&channel.id)
                    && ids.insert(&channel.id)
                    && channel.service_uuid.as_deref().is_none_or(allowed_service)
                    && valid_uuid(&channel.characteristic_uuid)
                    && !standard_input_characteristic(&channel.characteristic_uuid)
                    && (1..=MAX_FRAME).contains(&channel.max_length)
                    && (1..=2).contains(&channel.operations.len())
                    && (channel.operations.len() == 1
                        || channel.operations[0] != channel.operations[1])
                    && channel.prefix.len() <= channel.max_length
            })
    }
}
