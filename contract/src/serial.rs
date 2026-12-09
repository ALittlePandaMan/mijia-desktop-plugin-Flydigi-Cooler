use crate::package::{identifier, Kind, Model, Operation};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Serial {
    pub vendor_id: u16,
    pub product_id: u16,
    pub baud_rate: u32,
    pub max_frame: usize,
    pub channels: BTreeMap<String, Channel>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    Read,
    Write,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Channel {
    pub control: String,
    pub operation: Operation,
    pub direction: Direction,
    pub length: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prefix: Vec<u8>,
}

impl Serial {
    pub(crate) fn valid(&self, model: &Model) -> bool {
        self.vendor_id != 0
            && self.product_id != 0
            && (1200..=3_000_000).contains(&self.baud_rate)
            && (1..=1024).contains(&self.max_frame)
            && (1..=256).contains(&self.channels.len())
            && self.channels.iter().all(|(id, channel)| {
                identifier(id)
                    && (1..=self.max_frame).contains(&channel.length)
                    && channel.prefix.len() <= channel.length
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

#[cfg(test)]
mod tests {
    use crate::package::Package;
    use serde_json::json;

    #[test]
    fn serial_binds_vid_pid_length_controls_and_permissions() {
        let mut manifest = json!({
            "pluginApi":2, "id":"mock-serial", "name":"Mock serial", "version":"1.0.0",
            "host":">=0.1.4", "description":"Serial transport fixture",
            "extensions":{"permissions":["serial"]},
            "devices":[{
                "id":"strip", "name":"Serial strip",
                "controls":[{"id":"level","label":"Level","kind":"range","ranges":[{"min":0,"max":100,"step":1}]}],
                "serial":{"vendorId":65535,"productId":1,"baudRate":115200,"maxFrame":6,"channels":{
                    "query":{"control":"level","operation":"read","direction":"write","length":2,"prefix":[90]},
                    "reply":{"control":"level","operation":"read","direction":"read","length":4,"prefix":[91]},
                    "write":{"control":"level","operation":"write","direction":"write","length":4}
                }},
                "tick":{"label":"Tick","intervalMs":500,"reads":["level"],"writes":["level"]}
            }]
        });
        let accepted = |manifest: &serde_json::Value| {
            Package::read_manifest(manifest.to_string().as_bytes(), None).is_ok()
        };
        assert!(accepted(&manifest));
        manifest["devices"][0]["tick"]["intervalMs"] = json!(499);
        assert!(!accepted(&manifest));
        manifest["devices"][0]["tick"]["intervalMs"] = json!(500);
        manifest["devices"][0]["serial"]["channels"]["reply"]["length"] = json!(7);
        assert!(!accepted(&manifest));
        manifest["devices"][0]["serial"]["channels"]["reply"]["length"] = json!(4);
        manifest["extensions"]["permissions"] = json!([]);
        assert!(!accepted(&manifest));
    }
}
