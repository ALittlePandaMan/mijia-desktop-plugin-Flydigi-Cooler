use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

use crate::package::{label, Kind, Model};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Metric {
    CpuTemperature,
    CpuUtilization,
    GpuTemperature,
    GpuUtilization,
    MemoryUtilization,
    GpuPower,
    GpuFanSpeed,
    CpuPower,
    CpuFrequency,
    CpuFanSpeed,
    SystemFanSpeed,
    GpuHotspotTemperature,
    GpuFrequency,
    GpuFanRpm,
    DiskTemperature,
}

impl Metric {
    pub const ALL: [Self; 15] = [
        Self::CpuTemperature, Self::CpuUtilization, Self::GpuTemperature,
        Self::GpuUtilization, Self::MemoryUtilization, Self::GpuPower, Self::GpuFanSpeed,
        Self::CpuPower, Self::CpuFrequency, Self::CpuFanSpeed, Self::SystemFanSpeed,
        Self::GpuHotspotTemperature, Self::GpuFrequency, Self::GpuFanRpm, Self::DiskTemperature,
    ];

    pub fn unit(self) -> &'static str {
        match self {
            Self::CpuTemperature | Self::GpuTemperature | Self::GpuHotspotTemperature
            | Self::DiskTemperature => "°C",
            Self::CpuUtilization | Self::GpuUtilization | Self::MemoryUtilization
            | Self::GpuFanSpeed => "%",
            Self::CpuPower | Self::GpuPower => "W",
            Self::CpuFrequency | Self::GpuFrequency => "MHz",
            Self::CpuFanSpeed | Self::SystemFanSpeed | Self::GpuFanRpm => "RPM",
        }
    }

    pub fn accepts(self, value: i32) -> bool {
        match self {
            Self::CpuTemperature => (1..=125).contains(&value),
            Self::GpuTemperature | Self::GpuHotspotTemperature => (1..=130).contains(&value),
            Self::DiskTemperature => (1..=105).contains(&value),
            Self::CpuUtilization | Self::GpuUtilization | Self::MemoryUtilization
            | Self::GpuFanSpeed => (0..=100).contains(&value),
            Self::CpuPower => (1..=1000).contains(&value),
            Self::GpuPower => (0..=2000).contains(&value),
            Self::CpuFrequency | Self::GpuFrequency => (1..=12000).contains(&value),
            Self::CpuFanSpeed | Self::SystemFanSpeed | Self::GpuFanRpm => (0..=30000).contains(&value),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HostInfo {
    CpuName,
    CpuSpecs,
    MotherboardName,
    BiosVersion,
    MemorySummary,
    GpuSummary,
    StorageSummary,
    OsVersion,
    BatterySummary,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub value: i32,
    pub sampled_at: i64,
    pub unit: &'static str,
    pub source: &'static str,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Tick {
    pub label: String,
    pub interval_ms: u32,
    pub reads: Vec<String>,
    pub writes: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub reply_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after_control: Option<String>,
    #[serde(default)]
    pub stop_on: Vec<String>,
    #[serde(default)]
    pub metrics: Vec<Metric>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guard: Option<Guard>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_alive_ms: Option<u32>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Guard {
    pub control: String,
    pub value: Value,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Tick {
    pub(crate) fn valid(&self, model: &Model) -> bool {
        let distinct = |ids: &[String]| ids.iter().collect::<BTreeSet<_>>().len() == ids.len();
        let has = |id: &str, allowed: fn(Kind) -> bool| {
            model
                .controls
                .iter()
                .any(|control| control.id == id && allowed(control.kind))
        };
        label(&self.label, 72)
            && (500..=60000).contains(&self.interval_ms)
            && (!self.reply_only || (model.ble_gatt.is_some() && self.keep_alive_ms.is_none()))
            && self
                .keep_alive_ms
                .is_none_or(|time| (self.interval_ms..=60000).contains(&time))
            && (1..=8).contains(&self.reads.len())
            && distinct(&self.reads)
            && (1..=4).contains(&self.writes.len())
            && distinct(&self.writes)
            && self
                .after_control
                .as_ref()
                .is_none_or(|id| has(id, |kind| kind != Kind::Action))
            && self.stop_on.len() <= 8
            && distinct(&self.stop_on)
            && self.metrics.iter().collect::<BTreeSet<_>>().len() == self.metrics.len()
            && self.guard.as_ref().is_none_or(|guard| {
                self.reads.contains(&guard.control)
                    && model.controls.iter().any(|control| {
                        control.id == guard.control
                            && control.local_default.is_none()
                            && control.accepts(&guard.value)
                    })
            })
            && self
                .reads
                .iter()
                .all(|id| has(id, |kind| kind != Kind::Action))
            && self.writes.iter().all(|id| {
                (self.reply_only != self.reads.contains(id))
                    && model
                        .controls
                        .iter()
                        .any(|control| control.id == *id && control.local_default.is_none())
                    && has(id, |kind| {
                        matches!(kind, Kind::Range | Kind::Switch | Kind::Enum | Kind::Color | Kind::Palette)
                    })
            })
            && self
                .stop_on
                .iter()
                .all(|id| has(id, |kind| kind != Kind::Reading))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TickRequest<'a> {
    pub model_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<&'a str>,
    pub readings: &'a BTreeMap<String, Value>,
    pub telemetry: BTreeMap<Metric, Sample>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TickTarget {
    pub control_id: String,
    pub value: Value,
}
