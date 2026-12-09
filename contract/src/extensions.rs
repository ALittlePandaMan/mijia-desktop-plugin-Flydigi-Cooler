use super::{
    invalid,
    package::{identifier, label, Kind, Manifest},
    Result,
};
use semver::{Op, Version, VersionReq};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Extensions {
    pub permissions: BTreeSet<Permission>,
    pub settings: Vec<Setting>,
    pub actions: Vec<Action>,
    pub icon: Option<String>,
    pub views: BTreeMap<String, DeviceView>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    Hid,
    BluetoothStatus,
    BleGatt,
    HostTelemetry,
    Wmi,
    Ioctl,
    Display,
    Gpu,
    Https,
    LocalHttp,
    Serial,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub id: String,
    pub label: String,
    #[serde(flatten)]
    pub spec: Field,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Field {
    Toggle {
        default: bool,
    },
    Number {
        default: i32,
        min: i32,
        max: i32,
        step: u32,
    },
    Choice {
        default: String,
        options: Vec<String>,
    },
    Text {
        default: String,
    },
    Secret {},
}
impl Field {
    pub fn default_value(&self) -> Value {
        match self {
            Self::Toggle { default } => (*default).into(),
            Self::Number { default, .. } => (*default).into(),
            Self::Choice { default, .. } | Self::Text { default } => default.clone().into(),
            Self::Secret {} => Value::Null,
        }
    }
    pub fn accepts(&self, value: &Value) -> bool {
        match self {
            Self::Toggle { .. } => value.is_boolean(),
            Self::Number { min, max, step, .. } => value.as_i64().is_some_and(|n| {
                n >= i64::from(*min)
                    && n <= i64::from(*max)
                    && *step > 0
                    && (n - i64::from(*min)) % i64::from(*step) == 0
            }),
            Self::Choice { options, .. } => value.as_str().is_some_and(|s| {
                !options.is_empty()
                    && options.len() <= 32
                    && options.iter().all(|v| label(v, 72))
                    && options.iter().collect::<BTreeSet<_>>().len() == options.len()
                    && options.iter().any(|v| v == s)
            }),
            Self::Text { .. } => value
                .as_str()
                .is_some_and(|s| s.len() <= 512 && !s.chars().any(char::is_control)),
            Self::Secret {} => value.is_null(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub id: String,
    pub label: String,
    #[serde(flatten)]
    pub operation: ActionKind,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum ActionKind {
    Local {},
    Http {
        url: String,
        method: Method,
        #[serde(default)]
        bearer: Option<String>,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Method {
    GET,
    POST,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceView {
    pub image: Option<String>,
    pub connection: Option<String>,
    pub online: Option<Value>,
    pub battery: Option<String>,
    pub summary: Vec<String>,
    pub readiness: Option<String>,
    pub sections: Vec<Section>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header_layout: Option<ProductHeader>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_header: Option<ProductHeader>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_page: Option<crate::detail::DetailPage>,
    pub rules: BTreeMap<String, Rule>,
    pub stages: Option<Stages>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProductHeader {
    pub metrics: Vec<String>,
    pub status: Vec<String>,
    pub icons: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskOption {
    pub id: String,
    pub value: i32,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stages {
    pub active: String,
    pub count: Option<String>,
    pub remove: Option<String>,
    pub slots: Vec<String>,
    pub value: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rule {
    pub source: String,
    pub allowed: Vec<Value>,
    #[serde(default)]
    pub scoped: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Section {
    pub title: Option<String>,
    pub items: Vec<Widget>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Widget {
    pub kind: WidgetKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header_switch: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub when: Vec<Rule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub segments: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_option: Option<TaskOption>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apply_action: Option<String>,
    pub controls: Vec<String>,
    pub scale: Option<f64>,
    pub suffix: Option<String>,
    pub quick_step: Option<u32>,
    pub minimum: Option<i32>,
    pub off_label: Option<String>,
    #[serde(default)]
    pub icons: BTreeMap<String, String>,
    #[serde(default)]
    pub omit: Vec<i32>,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WidgetKind {
    Control,
    Range,
    Brightness,
    Discrete,
    Choices,
    Switches,
    Rate,
    Stages,
    Stepper,
    Sleep,
    Hidden,
    Readings,
}

pub fn asset_path(path: &str) -> bool {
    path.strip_prefix("assets/")
        .and_then(|s| s.rsplit_once('.'))
        .is_some_and(|(name, ext)| {
            identifier(name) && !name.contains('.') && matches!(ext, "webp" | "png")
        })
}
impl Extensions {
    pub fn assets(&self) -> BTreeSet<&str> {
        self.icon
            .as_deref()
            .into_iter()
            .chain(self.views.values().filter_map(|v| v.image.as_deref()))
            .collect()
    }
    pub fn validate(&self, m: &Manifest) -> Result<()> {
        if self.assets().iter().any(|s| !asset_path(s)) || self.assets().len() > 192 {
            return Err(invalid("extensions 的图片路径无效。"));
        }
        let needs = |p| self.permissions.contains(&p);
        let system_permissions = m.devices.iter().filter_map(|model| model.system.as_ref())
            .flat_map(|system| system.channels.values()).all(|channel| {
                use crate::system::Capability;
                needs(match channel.capability {
                    Capability::Wmi => Permission::Wmi,
                    Capability::Ioctl => Permission::Ioctl,
                    Capability::Display => Permission::Display,
                    Capability::Gpu => Permission::Gpu,
                })
            });
        if !system_permissions || (m.devices.iter().any(|model| !model.interfaces.is_empty()) && !needs(Permission::Hid))
            || (m.devices.iter().any(|model| model.serial.is_some()) && !needs(Permission::Serial))
            || (m.devices.iter().any(|model| model.local_http.is_some()) && !needs(Permission::LocalHttp))
            || (m.devices.iter().any(|model| model.ble_gatt.is_some()) && !needs(Permission::BleGatt))
            || (m.devices.iter().any(|model| {
                model.controls.iter().any(super::package::Control::is_host_reading)
                    || model.tasks().any(|(_, tick)| !tick.metrics.is_empty())
            }) && !needs(Permission::HostTelemetry))
            || (m.devices.iter().any(|d| !d.bluetooth_names.is_empty())
                && !needs(Permission::BluetoothStatus))
        {
            return Err(invalid("extensions.permissions 缺少设备权限。"));
        }
        if self.settings.len() > 32
            || self.actions.len() > 32
            || (m.devices.is_empty() && self.settings.is_empty() && self.actions.is_empty())
        {
            return Err(invalid("extensions 的配置或操作数量无效。"));
        }
        let mut keys = BTreeSet::new();
        for (i, s) in self.settings.iter().enumerate() {
            if !identifier(&s.id)
                || !keys.insert(&s.id)
                || !label(&s.label, 72)
                || !s.spec.accepts(&s.spec.default_value())
            {
                return Err(invalid(&format!(
                    "extensions.settings[{i}] 的字段或默认值无效。"
                )));
            }
        }
        keys.clear();
        for (i, a) in self.actions.iter().enumerate() {
            let allowed = match &a.operation {
                ActionKind::Local {} => true,
                ActionKind::Http { url, bearer, .. } => {
                    needs(Permission::Https)
                        && url.len() <= 1024
                        && url::Url::parse(url).is_ok_and(|u| {
                            u.scheme() == "https"
                                && u.username().is_empty()
                                && u.password().is_none()
                                && u.fragment().is_none()
                                && u.host().is_some()
                        })
                        && bearer.as_ref().is_none_or(|id| {
                            self.settings
                                .iter()
                                .any(|s| s.id == *id && matches!(s.spec, Field::Secret {}))
                        })
                }
            };
            if !allowed || !identifier(&a.id) || !keys.insert(&a.id) || !label(&a.label, 72) {
                return Err(invalid(&format!(
                    "extensions.actions[{i}] 的操作或权限无效。"
                )));
            }
        }
        for (model, view) in &self.views {
            let Some(d) = m.devices.iter().find(|d| d.id == *model) else {
                return Err(invalid("extensions.views 引用了未知型号。"));
            };
            let known = |key: &String| d.controls.iter().any(|c| c.id == *key);
            let invalid_view = || invalid(&format!("extensions.views.{model} 的控件绑定无效。"));
            let find = |id: &str| d.controls.iter().find(|control| control.id == id);
            let at = |field: &str| {
                invalid(&format!(
                    "extensions.views.{model}.{field} 的控件绑定无效。"
                ))
            };
            if let Some(page) = &view.detail_page {
                page.validate(d, &self.assets(), &m.host).map_err(|error|
                    invalid(&format!("extensions.views.{model}.detailPage。{}", error.message)))?;
            }
            if !view.summary.iter().chain(&view.readiness).all(|id| find(id).is_some_and(|c| c.kind != Kind::Action))
                || view.summary.len() > 32
                || view.sections.len() > 32
            {
                return Err(invalid_view());
            }
            if let Some(header) = &view.header_layout {
                let minimum = Version::new(0, 1, 5);
                let requires_minimum = VersionReq::parse(&m.host).is_ok_and(|requirement|
                    requirement.comparators.iter().any(|bound|
                        matches!(bound.op, Op::Greater | Op::GreaterEq | Op::Exact | Op::Caret | Op::Tilde)
                        && bound.pre.is_empty()
                        && Version::new(bound.major, bound.minor.unwrap_or(0), bound.patch.unwrap_or(0)) >= minimum));
                if !requires_minimum {
                    return Err(invalid("分组读数页头要求客户端 0.1.5 或更高版本。"));
                }
                let unique: BTreeSet<_> = header.metrics.iter().chain(&header.status).collect();
                if view.product_header.is_some() || unique.is_empty()
                    || unique.len() != header.metrics.len() + header.status.len() {
                    return Err(at("headerLayout"));
                }
            }
            let header = view.header_layout.as_ref().map(|header| ("headerLayout", header))
                .or_else(|| view.product_header.as_ref().map(|header| ("productHeader", header)));
            if let Some((field, header)) = header {
                if header.metrics.len() > 3 || header.status.len() > 3
                    || !header.metrics.iter().chain(&header.status).all(|id| view.summary.contains(id) && find(id).is_some_and(|c| c.kind == Kind::Reading))
                    || !header.icons.iter().all(|(id, icon)| header.status.contains(id) && widget_icons().contains(icon)) {
                    return Err(at(field));
                }
            }
            match (&view.connection, &view.online) {
                (None, None) => {}
                (Some(id), Some(value))
                    if find(id).is_some_and(|control| control.accepts(value)) => {}
                _ => return Err(at("connection/online")),
            }
            if view.battery.as_ref().is_some_and(|id| {
                find(id).is_none_or(|control| matches!(control.kind, Kind::Switch))
            }) {
                return Err(at("battery"));
            }
            for (key, rule) in &view.rules {
                if !known(key) || rule.allowed.is_empty() || rule.allowed.len() > 32 {
                    return Err(at(&format!("rules.{key}")));
                }
                if !find(&rule.source)
                    .is_some_and(|source| rule.allowed.iter().all(|v| source.accepts(v)))
                {
                    return Err(at(&format!("rules.{key}.source")));
                }
                if rule.scoped
                    && view
                        .rules
                        .get(&rule.source)
                        .is_some_and(|source| source.scoped)
                {
                    return Err(at(&format!("rules.{key}.scoped")));
                }
                let mut seen = BTreeSet::new();
                let mut next = key;
                while let Some(r) = view.rules.get(next) {
                    if !seen.insert(next) {
                        return Err(at(&format!("rules.{key}")));
                    }
                    next = &r.source;
                }
            }
            if let Some(s) = &view.stages {
                let n = s.slots.len();
                let keys: BTreeSet<_> = s
                    .slots
                    .iter()
                    .chain([&s.active, &s.value])
                    .chain(&s.remove)
                    .chain(&s.count)
                    .collect();
                let picker = |id: &str| {
                    find(id).is_some_and(|control| {
                        control.kind == Kind::Range
                            && (1..=n).all(|value| control.accepts(&Value::from(value)))
                    })
                };
                if !(1..=32).contains(&n)
                    || keys.len()
                        != n + 2 + usize::from(s.remove.is_some()) + usize::from(s.count.is_some())
                    || find(&s.active).is_none_or(|control| {
                        control.kind != Kind::Enum
                            || control
                                .options
                                .iter()
                                .any(|option| !(1..=n as i32).contains(&option.value))
                    })
                    || s.slots
                        .iter()
                        .chain([&s.value])
                        .any(|id| find(id).is_none_or(|control| control.kind != Kind::Range))
                    || s.count.as_deref().is_some_and(|id| !picker(id))
                    || s.remove
                        .as_deref()
                        .is_some_and(|id| s.count.is_none() || !picker(id))
                {
                    return Err(at("stages"));
                }
            }
            let mut used = BTreeSet::new();
            let mut task_options = BTreeSet::new();
            for (section_index, section) in view.sections.iter().enumerate() {
                if section.title.as_ref().is_some_and(|s| !label(s, 72)) || section.items.len() > 32
                {
                    return Err(invalid_view());
                }
                for (item_index, w) in section.items.iter().enumerate() {
                    if w.header_switch.as_ref().is_some_and(|id| {
                        !matches!(w.kind, WidgetKind::Choices | WidgetKind::Rate | WidgetKind::Range | WidgetKind::Brightness | WidgetKind::Discrete | WidgetKind::Stages | WidgetKind::Stepper | WidgetKind::Sleep)
                            || w.controls.contains(id)
                            || !used.insert(id)
                            || find(id).is_none_or(|control| control.kind != Kind::Switch)
                    }) {
                        return Err(at("sections.headerSwitch"));
                    }
                    let kinds = w
                        .controls
                        .iter()
                        .filter_map(|id| d.controls.iter().find(|c| &c.id == id).map(|c| c.kind))
                        .collect::<Vec<_>>();
                    let valid_kind = match w.kind {
                        WidgetKind::Control => kinds.len() == 1,
                        WidgetKind::Readings => kinds.iter().all(|k| *k == Kind::Reading),
                        WidgetKind::Rate | WidgetKind::Choices => kinds == [Kind::Enum],
                        WidgetKind::Stages => {
                            kinds == [Kind::Enum]
                                && view
                                    .stages
                                    .as_ref()
                                    .is_some_and(|s| w.controls.first() == Some(&s.active))
                        }
                        WidgetKind::Stepper => kinds == [Kind::Range],
                        WidgetKind::Sleep => matches!(
                            kinds.as_slice(),
                            [Kind::Enum | Kind::Range] | [Kind::Enum | Kind::Range, Kind::Switch]
                        ),
                        WidgetKind::Range | WidgetKind::Brightness | WidgetKind::Discrete => {
                            matches!(kinds.as_slice(), [Kind::Range | Kind::Enum])
                        }
                        WidgetKind::Switches => kinds.iter().all(|k| *k == Kind::Switch),
                        WidgetKind::Hidden => true,
                    };
                    let first = w.controls.first().and_then(|id| find(id));
                    if w.when.len() > 8 || w.when.iter().any(|rule| rule.scoped || rule.allowed.is_empty() || rule.allowed.len() > 32
                        || !find(&rule.source).is_some_and(|c| rule.allowed.iter().all(|v| c.accepts(v)))) {
                        return Err(at("sections.when"));
                    }
                    if w.segments.is_some() && !matches!(w.kind, WidgetKind::Choices) {
                        return Err(at("sections.segments"));
                    }
                    if let Some(option) = &w.task_option {
                        if !matches!(w.kind, WidgetKind::Choices) || !first.is_some_and(|c| c.accepts(&Value::from(option.value)))
                            || !d.tasks().any(|(id, _)| id == option.id) || !task_options.insert(&option.id) {
                            return Err(at("sections.taskOption"));
                        }
                    }
                    if let Some(action) = &w.apply_action {
                        if !first.is_some_and(|c| c.local_default.is_some()
                            && find(action).is_some_and(|a| a.kind == Kind::Action && a.configuration.contains(&c.id))) {
                            return Err(at("sections.applyAction"));
                        }
                    }
                    if !valid_kind
                        || w.controls.is_empty()
                        || !w.controls.iter().all(|k| known(k) && used.insert(k))
                        || !w.valid_options()
                    {
                        return Err(at(&format!(
                            "sections[{section_index}].items[{item_index}]"
                        )));
                    }
                }
            }
            if let Some(stages) = &view.stages {
                let mut widgets = view.sections.iter().flat_map(|section| &section.items);
                let uses_stages = widgets.any(|widget| {
                    matches!(widget.kind, WidgetKind::Stages)
                        || matches!(widget.kind, WidgetKind::Stepper)
                            && widget.controls == [stages.value.as_str()]
                });
                if !uses_stages {
                    return Err(at("stages"));
                }
            }
        }
        Ok(())
    }
}

fn widget_icons() -> &'static BTreeSet<String> {
        static ICONS: std::sync::LazyLock<BTreeSet<String>> = std::sync::LazyLock::new(|| {
            serde_json::from_str(include_str!("../data/widget-icons.json"))
                .expect("plugin widget icons")
        });
        &ICONS
}

impl Widget {
    fn valid_options(&self) -> bool {
        use WidgetKind::*;
        let range = matches!(self.kind, Range | Brightness | Discrete | Sleep);
        let choices = matches!(self.kind, Choices);
        self.quick_step
            .is_none_or(|step| matches!(self.kind, Stepper) && step > 0)
            && self.scale.is_none_or(|scale| {
                range && scale.is_finite() && (0.0..=10000.0).contains(&scale) && scale > 0.0
            })
            && self.suffix.as_ref().is_none_or(|suffix| {
                range && suffix.chars().count() <= 32 && !suffix.chars().any(char::is_control)
            })
            && (self.minimum.is_none() || range)
            && self
                .off_label
                .as_ref()
                .is_none_or(|label_text| matches!(self.kind, Sleep) && label(label_text, 72))
            && (choices || self.omit.is_empty())
            && (choices || matches!(self.kind, Readings) || self.icons.is_empty())
            && self.icons.len() <= 32
            && self.icons.iter().all(|(value, name)| {
                widget_icons().contains(name)
                    && (value == "*"
                        || match self.kind {
                            Readings => self.controls.contains(value),
                            _ => value.parse::<i32>().is_ok_and(|number| number.to_string() == *value),
                        })
                    && (!matches!(self.kind, Readings) || !matches!(name.as_str(), "windows" | "macos"))
            })
            && self.omit.len() <= 32
    }
}

pub(super) fn reject_retired_household_access(ext: &Value) -> Result<()> {
    let is_retired = |name| matches!(name, Some("homeRead" | "homeWrite"));
    let retired = ext["permissions"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|permission| is_retired(permission.as_str()))
        || ext["actions"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|action| is_retired(action["kind"].as_str()));
    if retired {
        return Err(super::Error::new(
            "pluginRetiredCapability",
            "客户端已移除插件的米家家庭设备访问权限。请选择已移除此权限的插件版本。",
        ));
    }
    Ok(())
}

/// Serde flattens the tagged field into its enclosing object. Check the original keys
/// so ignored fields cannot imply a permission that the runtime does not implement.
pub(super) fn validate_members(ext: &Value) -> Result<()> {
    if let Some(permissions) = ext["permissions"].as_array() {
        let distinct = permissions
            .iter()
            .filter_map(Value::as_str)
            .collect::<BTreeSet<_>>();
        if distinct.len() != permissions.len() {
            return Err(invalid("extensions.permissions 包含重复权限。"));
        }
    }
    for group in ["settings", "actions"] {
        for (index, item) in ext[group].as_array().into_iter().flatten().enumerate() {
            let extras: &[&str] = match (group, item["kind"].as_str()) {
                ("settings", Some("text" | "toggle")) => &["default"],
                ("settings", Some("choice")) => &["default", "options"],
                ("settings", Some("number")) => &["min", "max", "step", "default"],
                ("actions", Some("http")) => &["url", "method", "bearer"],
                _ => &[],
            };
            if item.as_object().is_none_or(|obj| {
                obj.keys().any(|k| {
                    !["kind", "id", "label"].contains(&k.as_str()) && !extras.contains(&k.as_str())
                })
            }) {
                return Err(invalid(&format!(
                    "extensions.{group}[{index}] 包含未声明的字段。"
                )));
            }
        }
    }
    Ok(())
}
