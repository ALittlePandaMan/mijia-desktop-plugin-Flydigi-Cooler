use crate::package::{identifier, label, Model, Operation};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    Wmi,
    Ioctl,
    Display,
    Gpu,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct System {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    #[serde(default, rename = "match", skip_serializing_if = "Vec::is_empty")]
    pub selectors: Vec<Selector>,
    pub channels: BTreeMap<String, Channel>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub operations: BTreeMap<String, InlineRule>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Channel {
    pub capability: Capability,
    pub control: String,
    pub operation: Operation,
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuMetric {
    Temperature,
    FanPercent,
    FanRpm,
    PowerWatts,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuPowerControl {
    PowerLimitWatts,
    PowerOffsetPercent,
}

impl GpuPowerControl {
    pub fn vendor(self) -> GpuVendor {
        match self {
            Self::PowerLimitWatts => GpuVendor::Nvidia,
            Self::PowerOffsetPercent => GpuVendor::Amd,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuFanControl {
    FanMode,
    FanTargetPercent,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pci {
    #[serde(default, skip_serializing_if = "zero_domain")]
    pub domain: u32,
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

fn zero_domain(domain: &u32) -> bool {
    *domain == 0
}

impl Pci {
    pub fn valid(self) -> bool {
        self.device <= 31 && self.function <= 7
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GpuDevice {
    pub pci: Pci,
    pub vendor: GpuVendor,
    pub instance: String,
}

impl GpuDevice {
    pub fn valid(&self) -> bool {
        self.pci.valid()
            && self.vendor != GpuVendor::Any
            && (1..=255).contains(&self.instance.len())
            && self
                .instance
                .bytes()
                .all(|byte| byte.is_ascii_graphic() || byte == b' ')
    }
}

pub fn resolve_gpu<'a>(
    inventory: &'a [GpuDevice],
    vendor: GpuVendor,
    pci: Option<Pci>,
    gpu_index: Option<u8>,
) -> Option<&'a GpuDevice> {
    if vendor == GpuVendor::Any || (pci.is_some() && gpu_index.is_some()) {
        return None;
    }
    let selected = inventory
        .iter()
        .filter(|adapter| adapter.valid() && adapter.vendor == vendor);
    if let Some(pci) = pci {
        let mut matches = selected.filter(|adapter| adapter.pci == pci);
        let adapter = matches.next()?;
        return matches.next().is_none().then_some(adapter);
    }
    let mut devices: Vec<_> = selected.collect();
    devices.sort_unstable();
    devices.dedup();
    let adapter = *devices.get(usize::from(gpu_index.unwrap_or_default()))?;
    (devices
        .iter()
        .filter(|candidate| candidate.pci == adapter.pci)
        .count()
        == 1)
        .then_some(adapter)
}

/// Hardware operations bound to a manifest channel.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind",
    deny_unknown_fields
)]
pub enum InlineRule {
    ReadGpu {
        vendor: GpuVendor,
        pci: Option<Pci>,
        #[serde(skip_serializing_if = "Option::is_none")]
        gpu_index: Option<u8>,
        metric: GpuMetric,
        #[serde(default)]
        fan: u8,
    },
    GpuPower {
        control: GpuPowerControl,
        pci: Option<Pci>,
        #[serde(skip_serializing_if = "Option::is_none")]
        gpu_index: Option<u8>,
    },
    GpuFan {
        vendor: GpuVendor,
        control: GpuFanControl,
        pci: Option<Pci>,
        #[serde(skip_serializing_if = "Option::is_none")]
        gpu_index: Option<u8>,
        #[serde(default)]
        fan: u8,
    },
    ReadDisplayRates,
    SetDisplayRate {
        rates: Vec<i32>,
    },
    ReadWmiInteger {
        namespace: Namespace,
        class: String,
        property: String,
    },
    WmiMethod {
        class: String,
        method: String,
        operation: Operation,
        #[serde(default)]
        arguments: BTreeMap<String, WmiArgument>,
        output: Option<String>,
        status: Option<String>,
        guard: Option<MethodGuard>,
        #[serde(default)]
        ac_required_values: Vec<u32>,
        supply_guard: Option<MethodGuard>,
    },
    DeviceIoctl {
        device_name: String,
        operation: Operation,
        code: u32,
        #[serde(default)]
        input: Vec<u8>,
        #[serde(default)]
        output_bytes: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        write: Option<IoctlWrite>,
        #[serde(skip_serializing_if = "Option::is_none")]
        read: Option<IoctlRead>,
    },
}

fn default_ioctl_width() -> u8 {
    4
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IoctlWrite {
    pub offset: usize,
    #[serde(default = "default_ioctl_width")]
    pub width: u8,
    pub argument: WmiArgument,
}

impl IoctlWrite {
    fn valid(&self, buffer_len: usize) -> bool {
        self.argument.valid()
            && !matches!(self.argument, WmiArgument::Constant { .. })
            && match &self.argument {
                WmiArgument::Bytes { length } => {
                    self.width == 1 && *length <= buffer_len && self.offset <= buffer_len - *length
                }
                _ => {
                    matches!(self.width, 1 | 4)
                        && usize::from(self.width) <= buffer_len
                        && self.offset <= buffer_len - usize::from(self.width)
                        && (self.width == 4
                            || match &self.argument {
                                WmiArgument::Integer { max, .. } => *max <= u32::from(u8::MAX),
                                WmiArgument::Mapping { values } => {
                                    values.values().all(|v| *v <= u32::from(u8::MAX))
                                }
                                _ => false,
                            })
                }
            }
    }

    pub fn encode_into(&self, template: &[u8], value: &serde_json::Value) -> Option<Vec<u8>> {
        if !self.valid(template.len()) {
            return None;
        }
        let mut out = template.to_vec();
        match self.argument.encode(value)? {
            WmiValue::Scalar(number) if self.width == 1 => {
                out[self.offset] = u8::try_from(number).ok()?;
            }
            WmiValue::Scalar(number) if self.width == 4 => {
                out[self.offset..self.offset + 4].copy_from_slice(&number.to_le_bytes());
            }
            WmiValue::Bytes(bytes) => {
                out[self.offset..self.offset + bytes.len()].copy_from_slice(&bytes);
            }
            _ => return None,
        }
        Some(out)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IoctlRead {
    pub offset: usize,
    #[serde(default = "default_ioctl_width")]
    pub width: u8,
    #[serde(default)]
    pub shift: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mask: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub equals: Option<u32>,
}

impl IoctlRead {
    fn valid(&self, output_bytes: usize) -> bool {
        let bits = self.width.saturating_mul(8);
        matches!(self.width, 1 | 4)
            && usize::from(self.width) <= output_bytes
            && self.offset <= output_bytes - usize::from(self.width)
            && self.shift < bits
            && self.mask.is_none_or(|mask| mask != 0)
    }

    pub fn decode(&self, output: &[u8]) -> Option<serde_json::Value> {
        if !self.valid(output.len()) {
            return None;
        }
        let raw = if self.width == 1 {
            u32::from(output[self.offset])
        } else {
            let slice: [u8; 4] = output[self.offset..self.offset + 4].try_into().ok()?;
            u32::from_le_bytes(slice)
        };
        let shifted = raw >> self.shift;
        let masked = self.mask.map_or(shifted, |mask| shifted & mask);
        Some(match self.equals {
            Some(expected) => serde_json::Value::Bool(masked == expected),
            None => serde_json::Value::from(masked),
        })
    }
}

pub fn forbidden_device_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "physicaldrive",
        "harddisk",
        "volume",
        "partition",
        "mountpoint",
        "cdrom",
        "floppy",
        "tape",
        "ramdisk",
        "ntfs",
        "fat",
        "tcp",
        "udp",
        "rawip",
        "ip",
        "afd",
        "ndis",
        "con",
        "prn",
        "aux",
        "nul",
        "com",
        "lpt",
        "pipe",
        "mailslot",
        "globalroot",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum WmiArgument {
    Constant { value: u32 },
    Integer { min: u32, max: u32, step: u32 },
    Mapping { values: BTreeMap<String, u32> },
    Bytes { length: usize },
}

#[derive(Clone, Debug)]
pub enum WmiValue {
    Scalar(u32),
    Bytes(Vec<u8>),
}

impl WmiArgument {
    fn valid(&self) -> bool {
        match self {
            Self::Constant { .. } => true,
            Self::Integer { min, max, step } => {
                min <= max && *step > 0 && (max - min).is_multiple_of(*step)
            }
            Self::Mapping { values } => {
                (1..=32).contains(&values.len())
                    && values.keys().all(|s| {
                        matches!(s.as_str(), "false" | "true")
                            || s.parse::<u32>().is_ok_and(|n| n.to_string() == *s)
                    })
            }
            Self::Bytes { length } => (1..=64).contains(length),
        }
    }

    pub fn encode(&self, value: &serde_json::Value) -> Option<WmiValue> {
        let scalar = match self {
            Self::Constant { value } => *value,
            Self::Integer { min, max, step } => {
                let number = u32::try_from(value.as_u64()?).ok()?;
                if !(*min <= number
                    && number <= *max
                    && *step > 0
                    && (number - min).is_multiple_of(*step))
                {
                    return None;
                }
                number
            }
            Self::Mapping { values } if value.is_boolean() || value.is_u64() => {
                *values.get(&value.to_string())?
            }
            Self::Mapping { .. } => return None,
            Self::Bytes { length } => {
                let bytes = value.as_array().filter(|b| b.len() == *length)?;
                return bytes
                    .iter()
                    .map(|byte| u8::try_from(byte.as_u64()?).ok())
                    .collect::<Option<Vec<_>>>()
                    .map(WmiValue::Bytes);
            }
        };
        Some(WmiValue::Scalar(scalar))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MethodGuard {
    pub class: String,
    pub method: String,
    pub output: String,
    pub equals: Option<u32>,
    #[serde(default)]
    pub target_masks: BTreeMap<String, u32>,
}

impl MethodGuard {
    fn valid(&self) -> bool {
        symbol(&self.class)
            && symbol(&self.method)
            && symbol(&self.output)
            && self.equals.is_some() == self.target_masks.is_empty()
            && self.target_masks.len() <= 32
            && self.target_masks.iter().all(|(s, mask)| {
                mask.is_power_of_two() && s.parse::<u32>().is_ok_and(|n| n.to_string() == *s)
            })
    }

    pub fn permits(&self, value: &serde_json::Value, target: &serde_json::Value) -> bool {
        value
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .is_some_and(|actual| {
                self.equals.map_or_else(
                    || {
                        self.target_masks
                            .get(&target.to_string())
                            .is_some_and(|mask| actual & mask != 0)
                    },
                    |expected| actual == expected,
                )
            })
    }
}

impl InlineRule {
    pub fn gpu_device<'a>(&self, inventory: &'a [GpuDevice]) -> Option<&'a GpuDevice> {
        let (vendor, pci, gpu_index) = match self {
            Self::ReadGpu {
                vendor,
                pci,
                gpu_index,
                ..
            }
            | Self::GpuFan {
                vendor,
                pci,
                gpu_index,
                ..
            } => (*vendor, *pci, *gpu_index),
            Self::GpuPower {
                control,
                pci,
                gpu_index,
            } => (control.vendor(), *pci, *gpu_index),
            _ => return None,
        };
        resolve_gpu(inventory, vendor, pci, gpu_index)
    }

    pub fn needs_gpu(&self) -> bool {
        matches!(
            self,
            Self::ReadGpu { .. } | Self::GpuFan { .. } | Self::GpuPower { .. }
        )
    }

    pub fn broker_write(&self) -> bool {
        matches!(
            self,
            Self::GpuPower { .. }
                | Self::GpuFan { .. }
                | Self::WmiMethod {
                    operation: Operation::Write,
                    ..
                }
        )
    }

    pub fn matches(&self, channel: &Channel) -> bool {
        match (self, channel.capability, channel.operation) {
            (Self::GpuPower { .. } | Self::GpuFan { .. }, Capability::Gpu, _)
            | (Self::ReadGpu { .. }, Capability::Gpu, Operation::Read) => true,
            (Self::ReadDisplayRates, Capability::Display, Operation::Read)
            | (Self::SetDisplayRate { .. }, Capability::Display, Operation::Write)
            | (Self::ReadWmiInteger { .. }, Capability::Wmi, Operation::Read) => true,
            (Self::WmiMethod { operation, .. }, Capability::Wmi, phase) => *operation == phase,
            (Self::DeviceIoctl { operation, .. }, Capability::Ioctl, phase) => *operation == phase,
            _ => false,
        }
    }

    pub fn valid(&self) -> bool {
        let valid_location = |pci: &Option<Pci>, index: &Option<u8>| {
            pci.is_none_or(Pci::valid) && (pci.is_none() || index.is_none())
        };
        match self {
            Self::ReadGpu {
                vendor,
                pci,
                gpu_index,
                fan,
                metric,
            } => {
                *vendor != GpuVendor::Any
                    && valid_location(pci, gpu_index)
                    && *fan <= 15
                    && (*fan == 0 || matches!(metric, GpuMetric::FanPercent | GpuMetric::FanRpm))
            }
            Self::GpuPower { pci, gpu_index, .. } => valid_location(pci, gpu_index),
            Self::GpuFan {
                vendor,
                pci,
                gpu_index,
                fan,
                ..
            } => *vendor != GpuVendor::Any && valid_location(pci, gpu_index) && *fan <= 15,
            Self::ReadDisplayRates => true,
            Self::SetDisplayRate { rates } => {
                (1..=32).contains(&rates.len())
                    && rates.iter().all(|rate| (24..=1000).contains(rate))
            }
            Self::ReadWmiInteger {
                namespace,
                class,
                property,
            } => {
                symbol(class)
                    && symbol(property)
                    && (*namespace == Namespace::Wmi
                        || [
                            "Win32_Battery",
                            "Win32_BaseBoard",
                            "Win32_BIOS",
                            "Win32_ComputerSystem",
                            "Win32_PhysicalMemory",
                            "Win32_Processor",
                            "Win32_VideoController",
                        ]
                        .iter()
                        .any(|supported| class.eq_ignore_ascii_case(supported)))
            }
            Self::WmiMethod {
                class,
                method,
                operation,
                arguments,
                output,
                status,
                guard,
                ac_required_values,
                supply_guard,
            } => {
                symbol(class)
                    && symbol(method)
                    && arguments.len() <= 8
                    && arguments
                        .iter()
                        .all(|(name, arg)| symbol(name) && arg.valid())
                    && output.as_ref().is_none_or(|name| symbol(name))
                    && status.as_ref().is_none_or(|name| symbol(name))
                    && guard.as_ref().is_none_or(MethodGuard::valid)
                    && ac_required_values.len() <= 8
                    && (ac_required_values.is_empty() || *operation == Operation::Write)
                    && supply_guard
                        .as_ref()
                        .is_none_or(|guard| !ac_required_values.is_empty() && guard.valid())
                    && match operation {
                        Operation::Read => {
                            output.is_some()
                                && arguments
                                    .values()
                                    .all(|arg| matches!(arg, WmiArgument::Constant { .. }))
                        }
                        Operation::Write => {
                            output.is_none()
                                && arguments
                                    .values()
                                    .any(|arg| !matches!(arg, WmiArgument::Constant { .. }))
                        }
                    }
            }
            Self::DeviceIoctl {
                device_name,
                operation,
                code,
                input,
                output_bytes,
                write,
                read,
            } => {
                symbol(device_name)
                    && !forbidden_device_name(device_name)
                    && *code >= 0x8000_0000
                    && (*code & 3) == 0
                    && input.len() <= 64
                    && *output_bytes <= 64
                    && (!input.is_empty() || *output_bytes > 0)
                    && match operation {
                        Operation::Read => {
                            write.is_none()
                                && read.as_ref().is_some_and(|spec| spec.valid(*output_bytes))
                        }
                        Operation::Write => {
                            read.is_none()
                                && write.as_ref().is_some_and(|spec| spec.valid(input.len()))
                        }
                    }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Namespace {
    Wmi,
    Cimv2,
}

impl Namespace {
    pub fn name(self) -> &'static str {
        match self {
            Self::Wmi => "ROOT\\WMI",
            Self::Cimv2 => "ROOT\\CIMV2",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WmiClass {
    pub namespace: Namespace,
    pub class: String,
}

impl WmiClass {
    pub fn valid(&self) -> bool {
        symbol(&self.class)
    }
}

pub fn symbol(text: &str) -> bool {
    text.len() <= 80
        && text
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selector {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_manufacturer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_product_prefix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu: Option<GpuVendor>,
    pub family_prefix: Option<String>,
    pub version_prefix: Option<String>,
    pub model_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_wmi_classes: Vec<WmiClass>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Any,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Identity {
    pub manufacturer: String,
    pub model: String,
    pub family: String,
    pub board_manufacturer: String,
    pub board_product: String,
    pub gpu_vendors: BTreeSet<GpuVendor>,
    pub gpu_devices: Vec<GpuDevice>,
    pub version: String,
    pub wmi_classes: BTreeSet<WmiClass>,
}

impl Selector {
    pub fn valid(&self) -> bool {
        let prefixes = [
            &self.family_prefix,
            &self.version_prefix,
            &self.model_prefix,
            &self.board_manufacturer,
            &self.board_product_prefix,
        ];
        (prefixes.iter().any(|prefix| prefix.is_some())
            || self.gpu.is_some()
            || !self.required_wmi_classes.is_empty())
            && prefixes.into_iter().flatten().all(|prefix| {
                label(prefix, 80) && prefix.trim() == prefix && prefix.chars().count() >= 2
            })
            && self.required_wmi_classes.len() <= 8
            && self.required_wmi_classes.iter().all(WmiClass::valid)
            && self
                .required_wmi_classes
                .iter()
                .collect::<BTreeSet<_>>()
                .len()
                == self.required_wmi_classes.len()
    }

    pub fn matches(&self, machine: &Identity) -> bool {
        let matches = |prefix: &Option<String>, actual: &str, boundary: bool| {
            prefix.as_ref().is_none_or(|prefix| {
                let actual = actual.trim();
                actual
                    .get(..prefix.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
                    && (!boundary
                        || actual[prefix.len()..]
                            .chars()
                            .next()
                            .is_none_or(|ch| !ch.is_alphanumeric()))
            })
        };
        self.valid()
            && matches(&self.family_prefix, &machine.family, true)
            && matches(&self.version_prefix, &machine.version, true)
            && matches(&self.model_prefix, &machine.model, false)
            && matches(&self.board_manufacturer, &machine.board_manufacturer, true)
            && matches(&self.board_product_prefix, &machine.board_product, false)
            && self.gpu.is_none_or(|vendor| match vendor {
                GpuVendor::Any => !machine.gpu_vendors.is_empty(),
                _ => machine.gpu_vendors.contains(&vendor),
            })
            && self
                .required_wmi_classes
                .iter()
                .all(|class| machine.wmi_classes.contains(class))
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl System {
    pub fn requires_broker(&self) -> bool {
        self.channels.iter().any(|(id, channel)| {
            channel.operation == Operation::Write
                && self
                    .operations
                    .get(id)
                    .is_some_and(InlineRule::broker_write)
        })
    }

    pub fn matches(&self, machine: &Identity) -> bool {
        self.manufacturer.as_ref().is_none_or(|manufacturer| {
            manufacturer.eq_ignore_ascii_case(machine.manufacturer.trim())
        }) && (self
            .models
            .iter()
            .any(|model| model.eq_ignore_ascii_case(machine.model.trim()))
            || self
                .selectors
                .iter()
                .any(|selector| selector.matches(machine)))
    }

    pub(super) fn valid(&self, model: &Model) -> bool {
        !self.operations.is_empty()
            && self.operations.iter().all(|(id, rule)| {
                rule.valid()
                    && self
                        .channels
                        .get(id)
                        .is_some_and(|channel| rule.matches(channel))
            })
            && self
                .channels
                .iter()
                .all(|(id, channel)| channel.optional || self.operations.contains_key(id))
            && self
                .manufacturer
                .as_ref()
                .is_none_or(|manufacturer| label(manufacturer, 80))
            && (self.manufacturer.is_some()
                || (!self.selectors.is_empty()
                    && self.selectors.iter().all(|selector| {
                        selector.board_manufacturer.is_some()
                            || selector.board_product_prefix.is_some()
                            || selector.gpu.is_some()
                            || !selector.required_wmi_classes.is_empty()
                    })))
            && self.models.is_empty() != self.selectors.is_empty()
            && self.models.len() <= 32
            && self.models.iter().all(|name| label(name, 80))
            && self.selectors.len() <= 32
            && self.selectors.iter().all(Selector::valid)
            && (1..=64).contains(&self.channels.len())
            && self.channels.iter().all(|(id, channel)| {
                identifier(id)
                    && model.controls.iter().any(|control| {
                        control.local_default.is_none()
                            && control.id == channel.control
                            && match channel.operation {
                                Operation::Read => {
                                    !matches!(control.kind, crate::package::Kind::Action)
                                }
                                Operation::Write => {
                                    !matches!(control.kind, crate::package::Kind::Reading)
                                }
                            }
                    })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn gpu(vendor: GpuVendor, domain: u32, bus: u8, instance: &str) -> GpuDevice {
        GpuDevice {
            vendor,
            pci: Pci {
                domain,
                bus,
                device: 0,
                function: 0,
            },
            instance: instance.into(),
        }
    }

    #[test]
    fn gpu_logical_index_resolves_on_different_boards_and_sorts_by_domain() {
        let rule: InlineRule = serde_json::from_value(json!({
            "kind":"gpuPower", "control":"powerLimitWatts"
        }))
        .unwrap();
        for bus in [1, 3, 7] {
            let inventory = [gpu(GpuVendor::Nvidia, 0, bus, "target")];
            assert_eq!(rule.gpu_device(&inventory), Some(&inventory[0]));
        }
        let inventory = [
            gpu(GpuVendor::Nvidia, 2, 1, "second"),
            gpu(GpuVendor::Amd, 0, 1, "amd"),
            gpu(GpuVendor::Nvidia, 0, 7, "first"),
        ];
        assert_eq!(rule.gpu_device(&inventory), Some(&inventory[2]));
        assert_eq!(
            resolve_gpu(&inventory, GpuVendor::Nvidia, None, Some(1)),
            Some(&inventory[0])
        );
        assert!(resolve_gpu(&inventory, GpuVendor::Nvidia, None, Some(2)).is_none());
        assert_eq!(
            resolve_gpu(&inventory, GpuVendor::Amd, None, None),
            Some(&inventory[1])
        );
        assert_eq!(
            resolve_gpu(&inventory, GpuVendor::Nvidia, Some(inventory[0].pci), None),
            Some(&inventory[0])
        );
    }

    #[test]
    fn gpu_rejects_conflicting_selectors_and_ambiguous_identity() {
        let rule: InlineRule = serde_json::from_value(json!({
            "kind":"readGpu", "vendor":"nvidia", "metric":"temperature",
            "pci":{"bus":1,"device":0,"function":0}, "gpuIndex":0
        }))
        .unwrap();
        assert!(!rule.valid());
        let inventory = [
            gpu(GpuVendor::Nvidia, 0, 1, "old"),
            gpu(GpuVendor::Nvidia, 0, 1, "new"),
        ];
        assert!(resolve_gpu(&inventory, GpuVendor::Nvidia, None, None).is_none());
    }

    #[test]
    fn inline_wmi_rejects_system_management_and_invalid_byte_payloads() {
        let read = json!({"kind":"readWmiInteger","namespace":"cimv2","class":"Win32_Process","property":"ProcessId"});
        assert!(!serde_json::from_value::<InlineRule>(read).unwrap().valid());
        let write = json!({"kind":"wmiMethod","namespace":"cimv2","class":"Win32_Process","method":"Create","operation":"write"});
        assert!(serde_json::from_value::<InlineRule>(write).is_err());
        let curve = WmiArgument::Bytes { length: 3 };
        assert!(
            matches!(curve.encode(&json!([0, 40, 255])), Some(WmiValue::Bytes(bytes)) if bytes == [0, 40, 255])
        );
        for rejected in [
            json!([1, 2]),
            json!([0, 256, 1]),
            json!([0, -1, 1]),
            json!("010203"),
        ] {
            assert!(curve.encode(&rejected).is_none());
        }
    }

    #[test]
    fn board_selectors_bind_without_an_oem_and_require_all_conditions() {
        let selector: Selector = serde_json::from_value(json!({
            "boardManufacturer": "ASUSTeK", "boardProductPrefix": "PRIME", "gpu": "amd"
        }))
        .unwrap();
        let mut machine = Identity {
            board_manufacturer: "ASUSTeK Computer Inc.".into(),
            board_product: "PRIME X-Series".into(),
            ..Identity::default()
        };
        assert!(!selector.matches(&machine));
        machine.gpu_vendors.insert(GpuVendor::Amd);
        assert!(selector.matches(&machine));
        machine.board_product = "Other".into();
        assert!(!selector.matches(&machine));
    }

    #[test]
    fn series_and_sku_are_independent_and_require_verified_classes() {
        let system: System = serde_json::from_value(json!({
            "manufacturer":"LENOVO",
            "match":[{"versionPrefix":"Legion Y9000P","requiredWmiClasses":[{"namespace":"wmi","class":"LENOVO_GAMEZONE_DATA"}]}],
            "channels": {}
        })).unwrap();
        let mut identity = Identity {
            manufacturer: "Lenovo".into(),
            model: "83DE0009CD".into(),
            version: "Legion Y9000P IRX9".into(),
            ..Default::default()
        };
        assert!(!system.matches(&identity));
        identity.wmi_classes.insert(WmiClass {
            namespace: Namespace::Wmi,
            class: "LENOVO_GAMEZONE_DATA".into(),
        });
        assert!(system.matches(&identity));
        identity.version = "Legion Y9000PClone".into();
        assert!(!system.matches(&identity));
        identity.version = "Legion Y9000P IRX9".into();
        identity.manufacturer = "Another vendor".into();
        assert!(!system.matches(&identity));
    }

    #[test]
    fn device_ioctl_enforces_buffered_vendor_bounds_and_blocks_storage_names() {
        let write: InlineRule = serde_json::from_value(json!({
            "kind": "deviceIoctl",
            "deviceName": "EnergyDrv",
            "operation": "write",
            "code": 0x8310_20E8_u32,
            "input": [0, 0, 0, 0],
            "outputBytes": 4,
            "write": {
                "offset": 0,
                "width": 4,
                "argument": { "kind": "mapping", "values": { "false": 5, "true": 3 } }
            }
        }))
        .unwrap();
        assert!(write.valid());
        let InlineRule::DeviceIoctl { write: Some(spec), .. } = &write else { panic!() };
        assert_eq!(spec.encode_into(&[0, 0, 0, 0], &json!(true)).unwrap(), vec![3, 0, 0, 0]);
        assert_eq!(spec.encode_into(&[0, 0, 0, 0], &json!(false)).unwrap(), vec![5, 0, 0, 0]);

        let read: InlineRule = serde_json::from_value(json!({
            "kind": "deviceIoctl",
            "deviceName": "EnergyDrv",
            "operation": "read",
            "code": 0x8310_20F8_u32,
            "input": [255, 0, 0, 0],
            "outputBytes": 4,
            "read": { "offset": 0, "width": 4, "shift": 29, "mask": 1, "equals": 1 }
        }))
        .unwrap();
        assert!(read.valid());
        let InlineRule::DeviceIoctl { read: Some(reader), .. } = &read else { panic!() };
        assert_eq!(reader.decode(&(1u32 << 29).to_le_bytes()), Some(json!(true)));
        assert_eq!(reader.decode(&0u32.to_le_bytes()), Some(json!(false)));

        for invalid in [
            json!({"kind":"deviceIoctl","deviceName":"PhysicalDrive0","operation":"read","code":0x8310_20F8_u32,"input":[0,0,0,0],"outputBytes":4,"read":{"offset":0}}),
            json!({"kind":"deviceIoctl","deviceName":"EnergyDrv","operation":"read","code":0x0007_0000_u32,"input":[0,0,0,0],"outputBytes":4,"read":{"offset":0}}),
            json!({"kind":"deviceIoctl","deviceName":"EnergyDrv","operation":"read","code":0x8310_20F9_u32,"input":[0,0,0,0],"outputBytes":4,"read":{"offset":0}}),
        ] {
            assert!(!serde_json::from_value::<InlineRule>(invalid).unwrap().valid());
        }
    }
}
