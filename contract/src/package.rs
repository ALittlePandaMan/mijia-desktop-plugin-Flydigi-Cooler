use super::{invalid, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Cursor, Read},
};
use wasmi::{Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

pub const MAX_ZIP: usize = 5 * 1024 * 1024;
const MAX_MANIFEST: usize = 1024 * 1024;
pub const MAX_WASM: usize = 1024 * 1024;
const MAX_MESSAGE: usize = 32 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub plugin_api: u16,
    pub id: String,
    pub name: String,
    pub version: String,
    pub host: String,
    pub description: String,
    #[serde(default)]
    pub devices: Vec<Model>,
    pub extensions: super::extensions::Extensions,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub probes: Vec<Probe>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    report_profiles: HashMap<String, Vec<Report>>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Model {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub interfaces: Vec<Selector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ble_gatt: Option<crate::gatt::Gatt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick: Option<crate::automation::Tick>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ticks: BTreeMap<String, crate::automation::Tick>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<crate::system::System>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_http: Option<crate::local_http::LocalHttp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serial: Option<crate::serial::Serial>,
    #[serde(default)]
    pub reports: Vec<Report>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_profile: Option<String>,
    pub controls: Vec<Control>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_type: Option<DeviceType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection: Option<Connection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bluetooth_names: Vec<String>,
}

impl Model {
    pub fn tasks(&self) -> impl Iterator<Item = (&str, &crate::automation::Tick)> {
        self.tick.iter().map(|tick| ("default", tick))
            .chain(self.ticks.iter().map(|(id, tick)| (id.as_str(), tick)))
    }

    pub fn reply_only(&self, control: &str) -> bool {
        self.tasks().any(|(_, task)| task.reply_only && task.writes.iter().any(|id| id == control))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum DeviceType {
    Mouse,
    Keyboard,
    Controller,
    Audio,
    Keypad,
    Ups,
    Other,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Connection {
    Usb,
    Receiver,
    Bluetooth,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Probe {
    pub id: String,
    pub reports: Vec<Report>,
}
#[derive(Clone, Debug, Eq, PartialEq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selector {
    pub vendor_id: u16,
    pub product_id: u16,
    pub usage_page: u16,
    pub usage: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_name: Option<String>,
}

/// Standard keyboard and mouse collections are never exposed to adapters.
pub fn is_standard_input(usage_page: u16, usage: u16) -> bool {
    usage_page == 0x07 || (usage_page == 0x01 && matches!(usage, 0x02 | 0x06 | 0x07))
}

impl Selector {
    fn same_collection(&self, other: &Self) -> bool {
        self.vendor_id == other.vendor_id
            && self.product_id == other.product_id
            && self.usage_page == other.usage_page
            && self.usage == other.usage
    }

    pub fn matches(&self, actual: &Self) -> bool {
        self.same_collection(actual)
            && self.product_name.as_ref().is_none_or(|expected| {
                actual
                    .product_name
                    .as_ref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(expected))
            })
    }

    pub fn supports_collection(&self) -> bool {
        // USB-IF HID Usage Tables 1.7, table 3.1. Keyboard/keypad is excluded.
        static STANDARD_PAGES: std::sync::LazyLock<Vec<u16>> = std::sync::LazyLock::new(|| {
            serde_json::from_slice(include_bytes!("../data/hid-usage-pages.json"))
                .expect("assigned HID usage pages")
        });
        self.vendor_id != 0
            && self.product_id != 0
            && !is_standard_input(self.usage_page, self.usage)
            && (self.usage_page >= 0xff00 || STANDARD_PAGES.contains(&self.usage_page))
    }

    pub fn restricted_collection(&self) -> bool {
        self.usage_page < 0xff00
    }

    fn valid(&self) -> bool {
        self.supports_collection()
            && self.product_name.as_ref().is_none_or(|name| label(name, 120))
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    GetFeature,
    SetFeature,
    Input,
    Output,
}
impl Direction {
    pub fn sends(self) -> bool {
        matches!(self, Self::SetFeature | Self::Output)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Operation {
    Read,
    Write,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Report {
    pub direction: Direction,
    pub id: u8,
    pub length: usize,
    pub operations: Vec<Operation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prefix: Vec<u8>,
}
impl Report {
    fn valid(&self) -> bool {
        (1..=1024).contains(&self.length)
            && !self.operations.is_empty()
            && self.operations.len() <= 2
            && (self.operations.len() == 1 || self.operations[0] != self.operations[1])
            && (self.direction.sends() || self.prefix.is_empty())
            && self.prefix.len() < self.length
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Switch,
    Enum,
    Range,
    Reading,
    Curve,
    Color,
    Palette,
    Action,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OptionItem {
    pub label: String,
    pub value: i32,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NumericRange {
    pub min: i32,
    pub max: i32,
    pub step: i32,
}
impl NumericRange {
    fn valid(&self) -> bool {
        self.min <= self.max
            && self.step > 0
            && (i64::from(self.max) - i64::from(self.min)) % i64::from(self.step) == 0
    }
    fn contains(&self, n: i64) -> bool {
        (i64::from(self.min)..=i64::from(self.max)).contains(&n)
            && (n - i64::from(self.min)) % i64::from(self.step) == 0
    }
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Monotonic {
    Increasing,
    Decreasing,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Curve {
    pub x: Vec<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x_unit: Option<String>,
    pub y: NumericRange,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monotonic: Option<Monotonic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_control: Option<String>,
}
impl Curve {
    fn valid(&self) -> bool {
        (2..=32).contains(&self.x.len())
            && self.x.windows(2).all(|pair| pair[0] < pair[1])
            && self.x_unit.as_ref().is_none_or(|unit| label(unit, 16))
            && self.y.valid()
            && self.y.min < self.y.max
    }

    fn accepts(&self, values: &[Value]) -> bool {
        values.len() == self.x.len()
            && values.iter().all(|v| v.as_i64().is_some_and(|n| self.y.contains(n)))
            && values.windows(2).all(|pair| {
                let a = pair[0].as_i64();
                let b = pair[1].as_i64();
                match self.monotonic {
                    Some(Monotonic::Increasing) => a <= b,
                    Some(Monotonic::Decreasing) => a >= b,
                    None => true,
                }
            })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Palette {
    pub min_colors: usize,
    pub max_colors: usize,
}

fn color(value: &Value) -> bool {
    value.as_str().is_some_and(|color| {
        color.len() == 7 && color.starts_with('#')
            && color.as_bytes()[1..].iter().all(|n| n.is_ascii_digit() || (b'a'..=b'f').contains(n))
    })
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Control {
    pub id: String,
    pub label: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranges: Vec<NumericRange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<OptionItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curve: Option<Curve>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub palette: Option<Palette>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum_control: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum_control: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metric: Option<crate::automation::Metric>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_info: Option<crate::automation::HostInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_default: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub configuration: Vec<String>,
}
pub fn identifier(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && !text.starts_with(['.', '-'])
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.'))
}
pub fn digest_valid(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub fn label(text: &str, limit: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= limit && !text.chars().any(char::is_control)
}
impl Control {
    pub fn is_host_reading(&self) -> bool {
        self.metric.is_some() || self.host_info.is_some()
    }

    pub fn bound_controls(&self) -> (Option<&str>, Option<&str>) {
        let maximum = self.maximum_control.as_deref().or_else(|| {
            self.curve.as_ref().and_then(|curve| curve.maximum_control.as_deref())
        });
        (self.minimum_control.as_deref(), maximum)
    }

    fn valid_configuration(&self, controls: &[Control]) -> bool {
        self.configuration.is_empty() || self.kind == Kind::Action && self.configuration.len() <= 8
            && self.configuration.iter().collect::<HashSet<_>>().len() == self.configuration.len()
            && self.configuration.iter().all(|id| {
                controls.iter().any(|control| control.id == *id && control.local_default.is_some())
            })
    }

    fn valid_bounds(&self, controls: &[Control]) -> bool {
        fn visit<'a>(id: &'a str, controls: &'a [Control], path: &mut HashSet<&'a str>, checked: &mut HashSet<&'a str>) -> bool {
            if checked.contains(id) { return true; }
            if path.len() >= 32 || !path.insert(id) {
                return false;
            }
            let valid = controls.iter().find(|c| c.id == id).is_some_and(|source| {
                let (minimum, maximum) = source.bound_controls();
                matches!(source.kind, Kind::Range | Kind::Reading)
                    && [minimum, maximum].into_iter().flatten().all(|id| visit(id, controls, path, checked))
            });
            path.remove(id);
            if valid { checked.insert(id); }
            valid
        }
        let (minimum, maximum) = self.bound_controls();
        let mut path = HashSet::from([self.id.as_str()]);
        let mut checked = HashSet::new();
        [minimum, maximum].into_iter().flatten().all(|id| visit(id, controls, &mut path, &mut checked))
    }

    fn valid(&self) -> bool {
        if !identifier(&self.id)
            || !label(&self.label, 72)
            || self.unit.as_ref().is_some_and(|unit| !label(unit, 16))
        {
            return false;
        }
        if self.local_default.as_ref().is_some_and(|value| {
            self.metric.is_some() || matches!(self.kind, Kind::Reading | Kind::Action) || !self.accepts(value)
        }) || (self.is_host_reading() && self.kind != Kind::Reading)
            || (self.host_info.is_some() && (self.metric.is_some() || self.unit.is_some()))
            || (self.kind != Kind::Range && (self.minimum_control.is_some() || self.maximum_control.is_some()))
            || (self.kind == Kind::Curve) != self.curve.is_some()
            || (self.kind == Kind::Palette) != self.palette.is_some()
            || self.curve.as_ref().is_some_and(|curve| !curve.valid())
            || self.palette.as_ref().is_some_and(|palette| {
                palette.min_colors == 0 || palette.min_colors > palette.max_colors
                    || palette.max_colors > 16
            })
        {
            return false;
        }
        match self.kind {
            Kind::Range => {
                (1..=8).contains(&self.ranges.len())
                    && self.ranges.iter().all(NumericRange::valid)
                    && self.ranges.windows(2).all(|w| w[0].max < w[1].min)
                    && self.options.is_empty()
            }
            kind => {
                if !self.ranges.is_empty() {
                    return false;
                }
                if kind != Kind::Enum {
                    return self.options.is_empty();
                }
                let mut values = HashSet::new();
                (1..=32).contains(&self.options.len())
                    && self
                        .options
                        .iter()
                        .all(|item| label(&item.label, 72) && values.insert(item.value))
            }
        }
    }
    pub fn accepts(&self, value: &Value) -> bool {
        match self.kind {
            Kind::Switch => value.is_boolean(),
            Kind::Enum => value
                .as_i64()
                .is_some_and(|n| self.options.iter().any(|item| i64::from(item.value) == n)),
            Kind::Range => value
                .as_i64()
                .is_some_and(|n| self.ranges.iter().any(|range| range.contains(n))),
            Kind::Curve => self.curve.as_ref().zip(value.as_array())
                .is_some_and(|(curve, values)| curve.accepts(values)),
            Kind::Color => color(value),
            Kind::Palette => self.palette.as_ref().zip(value.as_array()).is_some_and(|(palette, values)| {
                (palette.min_colors..=palette.max_colors).contains(&values.len()) && values.iter().all(color)
            }),
            Kind::Action => value.is_null(),
            Kind::Reading => {
                value.as_i64().is_some()
                    || value.as_bool().is_some()
                    || value.as_str().is_some_and(|v| label(v, 128))
            }
        }
    }
}
impl Manifest {
    fn expand_report_profiles(&mut self) -> Result<()> {
        let profiles = std::mem::take(&mut self.report_profiles);
        if profiles.len() > 16
            || profiles.iter().any(|(id, reports)| {
                !identifier(id)
                    || reports.is_empty()
                    || reports.len() > 48
                    || !reports.iter().all(Report::valid)
            })
        {
            return Err(invalid("共享报文权限声明无效。"));
        }
        for model in &mut self.devices {
            if let Some(id) = model.report_profile.take() {
                let Some(profile) = profiles.get(&id).filter(|_| model.reports.is_empty()) else {
                    return Err(invalid("外设共享报文权限未找到或重复声明。"));
                };
                model.reports.clone_from(profile);
            }
        }
        Ok(())
    }

    fn validate(&self, host_version: Option<&semver::Version>) -> Result<()> {
        if self.host.len() > 160 {
            return Err(invalid("manifest.json 的 host 版本范围过长。"));
        }
        let host = semver::VersionReq::parse(&self.host)
            .map_err(|_| invalid("manifest.json 的 host 必须使用有效的 SemVer 版本范围。"))?;
        if let Some(host_version) = host_version.filter(|version| !host.matches(version)) {
            return Err(Error::new(
                "pluginHostVersion",
                format!(
                    "当前客户端版本为 {host_version}，此插件要求 {}。",
                    self.host
                ),
            ));
        }
        if !identifier(&self.id)
            || semver::Version::parse(&self.version).is_err()
            || self.version.len() > 64
            || !label(&self.name, 72)
            || !label(&self.description, 300)
            || self.devices.len() > 192
        {
            return Err(invalid(
                "manifest.json 的 id、name、version、description 或 devices 无效。",
            ));
        }
        self.extensions.validate(self)?;
        let mut models = HashSet::new();
        let mut selectors = Vec::<(&Selector, Option<&str>)>::new();
        let mut bluetooth_names = HashSet::new();
        let mut probes = HashSet::new();
        if self.probes.len() > 16
            || !self.probes.iter().all(|probe| {
                identifier(&probe.id)
                    && probes.insert(probe.id.as_str())
                    && (1..=16).contains(&probe.reports.len())
                    && probe.reports.iter().any(|report| !report.direction.sends())
                    && probe.reports.iter().all(|report| {
                        report.valid()
                            && report.operations == [Operation::Read]
                            && (!report.direction.sends() || !report.prefix.is_empty())
                    })
            })
        {
            return Err(invalid("设备识别报文声明无效。"));
        }
        let mut used_probes = HashSet::new();
        for model in &self.devices {
            let probe = model.probe.as_deref();
            let mut interfaces = HashSet::new();
            if !identifier(&model.id)
                || !models.insert(&model.id)
                || !label(&model.name, 72)
                || probe.is_some_and(|id| !probes.contains(id))
                || model.interfaces.len() > 12
                || (model.interfaces.is_empty() && model.ble_gatt.is_none() && model.system.is_none() && model.local_http.is_none() && model.serial.is_none())
                || (model.interfaces.is_empty() && (!model.reports.is_empty() || probe.is_some()))
                || model.ble_gatt.as_ref().is_some_and(|gatt| !gatt.valid())
                || model.serial.as_ref().is_some_and(|serial| !serial.valid(model))
                || model.local_http.as_ref().is_some_and(|http| !http.valid(model, &self.extensions.settings))
                || !model.interfaces.iter().all(|s| {
                    let overlaps = |other: &Selector| s.matches(other) || other.matches(s);
                    if !s.valid()
                        || !interfaces.insert(s)
                        || selectors.iter().any(|(other, previous)| {
                            overlaps(other) && (probe.is_none() || probe != *previous)
                        })
                    {
                        return false;
                    }
                    selectors.push((s, probe));
                    true
                })
                || model.bluetooth_names.len() > 12
                || !model.bluetooth_names.iter().all(|name| {
                    label(name, 120) && bluetooth_names.insert(name.to_ascii_lowercase())
                })
                || model.reports.len() > 48
                || !model.reports.iter().all(Report::valid)
                || model.system.as_ref().is_some_and(|system| !system.valid(model))
                || model.ticks.len() > 4
                || model.ticks.contains_key("default")
                || model.tasks().any(|(id, tick)| !identifier(id) || !tick.valid(model)
                    || (model.interfaces.is_empty() && model.ble_gatt.is_none() && model.system.is_none() && model.local_http.is_none() && model.serial.is_none()))
                || model.tasks().flat_map(|(_, tick)| &tick.writes)
                    .any(|control| model.tasks().filter(|(_, tick)| tick.writes.contains(control)).count() > 1)
                || model.controls.len() > 128
                || (!model.controls.is_empty() && model.controls.iter().all(|c| c.kind == Kind::Action))
                || (!model.controls.is_empty() && !model.interfaces.is_empty() && model.reports.is_empty())
            {
                return Err(invalid(&format!(
                    "devices.{} 的设备接口或报文声明无效。",
                    model.id
                )));
            }
            used_probes.extend(probe);
            let mut controls = HashSet::new();
            if !model
                .controls
                .iter()
                .all(|c| c.valid() && controls.insert(&c.id)
                    && c.valid_bounds(&model.controls)
                    && c.valid_configuration(&model.controls))
            {
                return Err(invalid(&format!(
                    "devices.{}.controls 的控件声明无效。",
                    model.id
                )));
            }
        }
        if used_probes != probes {
            return Err(invalid("设备识别规则未绑定型号。"));
        }
        Ok(())
    }
}

pub struct Package {
    pub manifest: Manifest,
    pub adapter: Vec<u8>,
}
pub fn read_member(
    zip: &mut zip::ZipArchive<Cursor<&[u8]>>,
    name: &str,
    limit: usize,
) -> Result<Vec<u8>> {
    let file = zip
        .by_name(name)
        .map_err(|_| invalid("插件包缺少必要文件。"))?;
    if !file.is_file() || file.is_symlink() {
        return Err(invalid(&format!("插件包中的 {name} 必须是普通文件。")));
    }
    if file.size() > limit as u64 {
        return Err(invalid(&format!(
            "插件包中的 {name} 超过 {} KiB。",
            limit / 1024
        )));
    }
    let mut data = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| invalid("无法读取插件包。"))?;
    if data.len() > limit {
        return Err(invalid("插件包文件过大。"));
    }
    Ok(data)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestHeader {
    plugin_api: u16,
    host: Option<String>,
}

fn manifest_error(error: serde_json::Error) -> Error {
    invalid(&format!(
        "manifest.json 第 {} 行第 {} 列无效。{}",
        error.line(),
        error.column(),
        error
    ))
}

impl Package {
    pub fn parse(bytes: &[u8], host_version: Option<&semver::Version>) -> Result<Self> {
        let package = Self::decode(bytes, host_version)?;
        let guest = Guest::new(&package.adapter)?;
        if package.manifest.devices.iter().any(|model| model.tasks().next().is_some()) && guest.tick.is_none() {
            return Err(invalid("声明后台周期的适配器必须导出 plugin_tick_v2。"));
        }
        Ok(package)
    }

    pub fn read_manifest(json: &[u8], host_version: Option<&semver::Version>) -> Result<Manifest> {
        if json.len() > MAX_MANIFEST {
            return Err(invalid("manifest.json 超过 1 MiB。"));
        }
        let header: ManifestHeader = serde_json::from_slice(json).map_err(manifest_error)?;
        match header.plugin_api {
            1 => {
                return Err(Error::new(
                    "pluginLegacyApi",
                    "此插件使用旧版接口（API v1）。请选择 API v2 插件包。",
                ))
            }
            2 => {}
            api => {
                return Err(Error::new(
                    "pluginUnsupportedApi",
                    format!("此插件使用 API v{api}，当前客户端支持 API v2。"),
                ))
            }
        }
        if let (Some(version), Some(required)) = (host_version, header.host.as_deref()) {
            if semver::VersionReq::parse(required).is_ok_and(|range| !range.matches(version)) {
                return Err(Error::new("pluginHostVersion", format!("当前客户端版本为 {version}，此插件要求 {required}。")));
            }
        }
        let raw: Value = serde_json::from_slice(json).map_err(manifest_error)?;
        super::extensions::reject_retired_household_access(&raw["extensions"])?;
        let mut manifest: Manifest = serde_json::from_slice(json).map_err(manifest_error)?;
        super::extensions::validate_members(&raw["extensions"])?;
        manifest.expand_report_profiles()?;
        manifest.validate(host_version)?;
        Ok(manifest)
    }

    pub fn decode(bytes: &[u8], host_version: Option<&semver::Version>) -> Result<Self> {
        if bytes.len() > MAX_ZIP {
            return Err(invalid("插件包超过 5 MiB。"));
        }
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|_| invalid("插件包不是有效的 ZIP。"))?;
        if !(2..=194 + crate::detail::MAX_FILES).contains(&zip.len()) {
            return Err(invalid("插件包成员数量无效。"));
        }
        let json = read_member(&mut zip, "manifest.json", MAX_MANIFEST)?;
        let manifest = Self::read_manifest(&json, host_version)?;
        super::assets::validate(&mut zip, &manifest)?;
        let adapter = read_member(&mut zip, "adapter.wasm", MAX_WASM)?;
        Ok(Self { manifest, adapter })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type", deny_unknown_fields)]
pub enum Step {
    SerialExchange {
        channel: String,
        #[serde(default)]
        data: Vec<u8>,
    },
    LocalHttpExchange {
        channel: String,
        #[serde(default)]
        data: Vec<u8>,
    },
    SystemExchange {
        channel: String,
        value: Value,
    },
    GattExchange {
        channel: String,
        #[serde(default)]
        data: Vec<u8>,
        #[serde(default, rename = "afterWrite")]
        after_write: bool,
    },
    Exchange {
        direction: Direction,
        id: u8,
        length: usize,
        #[serde(default)]
        data: Vec<u8>,
    },
    Value {
        value: Value,
        #[serde(default)]
        options: Option<Vec<i32>>,
    },
    ScopedValue {
        value: Value,
        #[serde(default)]
        options: Option<Vec<i32>>,
        scope: String,
    },
    ScopedSubmitted {
        scope: String,
    },
    Submitted,
    Unavailable,
}

pub struct Guest {
    store: Store<StoreLimits>,
    memory: wasmi::Memory,
    step: wasmi::TypedFunc<i32, i32>,
    tick: Option<wasmi::TypedFunc<i32, i32>>,
    pointer: usize,
}
fn runtime_error() -> Error {
    Error::new("offline", "插件适配器无法完成请求。")
}
impl Guest {
    pub fn new(bytes: &[u8]) -> Result<Self> {
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, bytes).map_err(|_| runtime_error())?;
        if module.imports().next().is_some() {
            return Err(invalid("插件适配器不能导入外部能力。"));
        }
        let limits = StoreLimitsBuilder::new()
            .memory_size(8 * 1024 * 1024)
            .table_elements(256)
            .instances(1)
            .memories(1)
            .tables(1)
            .build();
        let mut store = Store::new(&engine, limits);
        store.limiter(|limit| limit);
        store.set_fuel(100_000).map_err(|_| runtime_error())?;
        let instance = Linker::new(&engine)
            .instantiate(&mut store, &module)
            .map_err(|_| runtime_error())?
            .ensure_no_start(&mut store)
            .map_err(|_| invalid("插件适配器不能包含自动执行入口。"))?;
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or_else(runtime_error)?;
        let getter = instance
            .get_typed_func::<(), i32>(&store, "plugin_buffer_v1")
            .map_err(|_| runtime_error())?;
        let pointer = usize::try_from(getter.call(&mut store, ()).map_err(|_| runtime_error())?)
            .map_err(|_| runtime_error())?;
        if pointer
            .checked_add(MAX_MESSAGE)
            .is_none_or(|end| end > memory.data(&store).len())
        {
            return Err(runtime_error());
        }
        let step = instance
            .get_typed_func::<i32, i32>(&store, "plugin_step_v1")
            .map_err(|_| runtime_error())?;
        let tick = instance.get_typed_func::<i32, i32>(&store, "plugin_tick_v2").ok();
        Ok(Self {
            store,
            memory,
            step,
            tick,
            pointer,
        })
    }
    pub fn step(&mut self, input: &impl Serialize) -> Result<Step> {
        self.invoke(input)
    }
    pub fn tick(&mut self, input: &crate::automation::TickRequest<'_>) -> Result<Option<crate::automation::TickTarget>> {
        self.call(self.tick.ok_or_else(runtime_error)?, input)
    }

    pub fn invoke<T: serde::de::DeserializeOwned>(&mut self, input: &impl Serialize) -> Result<T> {
        self.call(self.step, input)
    }

    fn call<T: serde::de::DeserializeOwned>(&mut self, entry: wasmi::TypedFunc<i32, i32>, input: &impl Serialize) -> Result<T> {
        let input = serde_json::to_vec(input).map_err(|_| runtime_error())?;
        if input.len() > MAX_MESSAGE {
            return Err(runtime_error());
        }
        self.memory
            .write(&mut self.store, self.pointer, &input)
            .map_err(|_| runtime_error())?;
        self.store
            .set_fuel(1_000_000)
            .map_err(|_| runtime_error())?;
        let size = usize::try_from(
            entry.call(&mut self.store, input.len() as i32)
                .map_err(|_| runtime_error())?,
        )
        .map_err(|_| runtime_error())?;
        if size == 0 || size > MAX_MESSAGE {
            return Err(runtime_error());
        }
        let mut reply = vec![0; size];
        self.memory
            .read(&self.store, self.pointer, &mut reply)
            .map_err(|_| runtime_error())?;
        serde_json::from_slice(&reply).map_err(|_| runtime_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn manifest(page: u16, usage: u16) -> Value {
        json!({
            "pluginApi": 2, "id": "example.control", "name": "Controller", "version": "0.1.0",
            "host": ">=0.1.4", "description": "Offline example",
            "extensions": {"permissions": ["hid"]},
            "devices": [{
                "id": "controller", "name": "Controller", "deviceType": "controller",
                "connection": "bluetooth", "controls": [],
                "interfaces": [{"vendorId": 4660, "productId": 42, "usagePage": page, "usage": usage}],
                "reports": [
                    {"direction":"getFeature","id":3,"length":9,"operations":["read"]},
                    {"direction":"setFeature","id":4,"length":11,"operations":["read","write"],"prefix":[42]}
                ]
            }]
        })
    }

    #[test]
    fn requires_permission_and_exclusive_bindings_for_host_information() {
        let mut data = manifest(0xff00, 1);
        data["devices"][0]["controls"] =
            json!([{"id":"cpu-name","label":"CPU","kind":"reading","hostInfo":"cpuName"}]);
        assert!(Package::read_manifest(&serde_json::to_vec(&data).unwrap(), None).is_err());
        data["extensions"]["permissions"] = json!(["hid", "hostTelemetry"]);
        assert!(Package::read_manifest(&serde_json::to_vec(&data).unwrap(), None).is_ok());
        for (key, value) in [("metric", json!("cpuTemperature")), ("kind", json!("switch")),
            ("localDefault", json!("CPU")), ("unit", json!("MHz"))] {
            let mut incompatible = data.clone();
            incompatible["devices"][0]["controls"][0][key] = value;
            assert!(Package::read_manifest(&serde_json::to_vec(&incompatible).unwrap(), None).is_err(), "{key}");
        }
    }

    #[test]
    fn compound_values_reject_invalid_lengths_steps_and_order() {
        let mut base = manifest(0xff00, 1);
        base["devices"][0]["controls"] = json!([
            {"id":"maximum","label":"Maximum","kind":"range","ranges":[{"min":0,"max":100,"step":5}]},
            {"id":"curve","label":"Curve","kind":"curve","curve":{"x":[20,30,40],"maximumControl":"maximum",
             "y":{"min":0,"max":100,"step":5},"monotonic":"increasing"}},
            {"id":"palette","label":"Palette","kind":"palette","palette":{"minColors":1,"maxColors":2}},
            {"id":"reset","label":"Reset","kind":"action"}
        ]);
        let parse = |raw: &Value| Package::read_manifest(raw.to_string().as_bytes(), None);
        let valid = parse(&base).unwrap();
        let controls = &valid.devices[0].controls;
        assert!(controls[1].accepts(&json!([0, 25, 100])));
        assert!(!controls[1].accepts(&json!([0, 24, 100])));
        assert!(!controls[1].accepts(&json!([0, 50, 25])));
        assert!(!controls[1].accepts(&json!([0, 25])));
        assert!(controls[2].accepts(&json!(["#70bcff", "#ffff00"])));
        assert!(!controls[2].accepts(&json!(["#BAD"])));
        assert!(!controls[2].accepts(&json!(["#000000", "#000000", "#000000"])));
        assert!(controls[3].accepts(&Value::Null) && !controls[3].accepts(&Value::Bool(true)));
        base["devices"][0]["controls"][1]["curve"]["maximumControl"] = json!("unknown");
        assert!(parse(&base).is_err());
    }

    #[test]
    fn accepts_generic_hid_reports_and_rejects_standard_input() {
        for (page, usage) in [
            (1, 0),
            (1, 5),
            (5, 1),
            (8, 1),
            (12, 1),
            (0x59, 1),
            (0x84, 4),
            (0xff00, 1),
            (0xff00, 0),
        ] {
            let manifest =
                Package::read_manifest(manifest(page, usage).to_string().as_bytes(), None).unwrap();
            let selector = &manifest.devices[0].interfaces[0];
            assert_eq!(selector.restricted_collection(), page < 0xff00);
        }
        for (page, usage) in [
            (0, 1),
            (1, 2),
            (1, 6),
            (1, 7),
            (7, 4),
            (0x13, 1),
        ] {
            assert!(
                Package::read_manifest(manifest(page, usage).to_string().as_bytes(), None).is_err()
            );
        }
    }

    #[test]
    fn restricted_reports_allow_optional_prefix_in_read_queries_and_shared_profiles() {
        let mut data = manifest(0x0c, 1);
        let reports = data["devices"][0]["reports"].as_array_mut().unwrap();
        reports[1]["prefix"] = json!([]);
        reports[1]["operations"] = json!(["read"]);
        assert!(Package::read_manifest(data.to_string().as_bytes(), None).is_ok());
        let reports = data["devices"][0]
            .as_object_mut()
            .unwrap()
            .remove("reports")
            .unwrap();
        data["devices"][0]["reportProfile"] = json!("shared");
        data["reportProfiles"] = json!({"shared": reports});
        assert!(Package::read_manifest(data.to_string().as_bytes(), None).is_ok());
        data["reportProfiles"]["shared"][1]["prefix"] = json!([42]);
        assert!(Package::read_manifest(data.to_string().as_bytes(), None).is_ok());
    }

    #[test]
    fn validates_host_syntax_without_a_target_and_rejects_retired_capabilities() {
        let mut data = manifest(0xff00, 1);
        data["host"] = json!("invalid");
        assert!(Package::read_manifest(data.to_string().as_bytes(), None).is_err());
        data["host"] = json!(">=0.2.0");
        assert!(Package::read_manifest(data.to_string().as_bytes(), None).is_ok());
        let target = semver::Version::new(0, 1, 4);
        assert_eq!(
            Package::read_manifest(data.to_string().as_bytes(), Some(&target))
                .unwrap_err()
                .kind,
            "pluginHostVersion"
        );
        for retired in ["homeRead", "homeWrite"] {
            data["extensions"]["permissions"] = json!(["hid", retired]);
            assert_eq!(
                Package::read_manifest(data.to_string().as_bytes(), None)
                    .unwrap_err()
                    .kind,
                "pluginRetiredCapability"
            );
            data["extensions"]["permissions"] = json!(["hid"]);
            data["extensions"]["actions"] =
                json!([{"id":"retired","label":"Retired","kind":retired}]);
            assert_eq!(
                Package::read_manifest(data.to_string().as_bytes(), None)
                    .unwrap_err()
                    .kind,
                "pluginRetiredCapability"
            );
        }
    }
}
