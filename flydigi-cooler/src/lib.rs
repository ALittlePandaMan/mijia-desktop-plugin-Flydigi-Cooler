use mijia_peripheral_sdk::{
    export_adapter, export_tick, ConfiguredRequest, Next, Operation, Step, TickRequest, TickTarget,
    Transcript,
};

mod lights;
mod thermal;

fn frame(command: u8, data: &[u8]) -> Vec<u8> {
    let mut frame = vec![0x5a, 0xa5, command, data.len() as u8 + 2];
    frame.extend_from_slice(data);
    frame.push(frame[2..].iter().copied().fold(0u8, u8::wrapping_add));
    frame
}

fn device_variant(input: &mut Transcript<'_>) -> Next<&'static str> {
    input.gatt("variant-query", frame(0x09, &[]), false)?;
    let reply = input.gatt("variant-reply", vec![], true)?;
    match payload(reply, 0x09) {
        Some([0xff, ..]) => Ok("标准版"),
        Some([0x02, ..]) => Ok("EVA"),
        _ => Err(Step::Unavailable),
    }
}

fn pulse<'a>(input: &mut Transcript<'a>) -> Next<&'a [u8]> {
    payload(input.gatt("pulse", vec![], false)?, 0xef)
        .and_then(|bytes| bytes.get(..7))
        .ok_or(Step::Unavailable)
}

// Heartbeat byte 0 contains the input supply class in bits 5–6.
fn supply_cap(data: &[u8]) -> Option<u16> {
    match (data[0] >> 5) & 3 {
        1 => Some(2700),
        2 => Some(3300),
        3 => Some(4000),
        _ => None,
    }
}

const GEARS: [[u16; 3]; 4] = [
    [1300, 1700, 1900],
    [2100, 2400, 2700],
    [2800, 3000, 3300],
    [3500, 3700, 4000],
];

fn speed_bank(id: &str) -> Option<usize> {
    [
        "gear-1-speed",
        "gear-2-speed",
        "gear-3-speed",
        "gear-4-speed",
    ]
    .iter()
    .position(|key| *key == id)
}

fn exit_smart(io: &mut Transcript<'_>, live: &[u8]) -> Next<()> {
    if smart(live) {
        let stopped = exchange(io, "smart-stop", 0x24, &[])?;
        if stopped.first().is_none_or(|status| *status == 3) {
            return Err(Step::Unavailable);
        }
    }
    Ok(())
}

fn gear(data: &[u8]) -> u8 {
    ((data[0] >> 1) & 3) + 1
}
fn smart(data: &[u8]) -> bool {
    data[1] & 1 != 0
}
fn running(data: &[u8]) -> bool {
    data[0] & 1 == 0
}

fn exchange<'a>(io: &mut Transcript<'a>, id: &str, code: u8, data: &[u8]) -> Next<&'a [u8]> {
    io.gatt(&format!("{id}-send"), frame(code, data), false)?;
    let reply = io.gatt(&format!("{id}-reply"), vec![], true)?;
    payload(reply, code).ok_or(Step::Unavailable)
}

fn ack(io: &mut Transcript<'_>, id: &str, code: u8, data: &[u8]) -> Next<()> {
    if exchange(io, id, code, data)?
        .first()
        .is_some_and(|status| *status != 0)
    {
        Ok(())
    } else {
        Err(Step::Unavailable)
    }
}

fn actual(data: &[u8]) -> u16 {
    u16::from_le_bytes([data[3], data[4]])
}

fn target(data: &[u8]) -> u16 {
    u16::from_le_bytes([data[5], data[6]])
}

fn measured_speed(io: &mut Transcript<'_>, model: &str) -> Next<u16> {
    let live = pulse(io)?;
    let measured = actual(live);
    // Confirm an ambiguous zero with the standard model's speed query.
    if measured != 0 || model == "bs1" || !running(live) {
        return Ok(measured);
    }
    if device_variant(io)? != "标准版" {
        return Ok(measured);
    }
    let [low, high, _, _, ..] = exchange(io, "speed", 0x22, &[])? else {
        return Err(Step::Unavailable);
    };
    Ok(u16::from_le_bytes([*low, *high]))
}

fn payload(frame: &[u8], command: u8) -> Option<&[u8]> {
    let &[0x5a, 0xa5, reply, length, ..] = frame else {
        return None;
    };
    let checksum_index = usize::from(length) + 2;
    if reply != command || checksum_index < 4 || frame.len() <= checksum_index {
        return None;
    }
    let checksum = frame[2..checksum_index]
        .iter()
        .copied()
        .fold(0u8, u8::wrapping_add);
    (frame[checksum_index] == checksum).then(|| &frame[4..checksum_index])
}

fn run(config: &ConfiguredRequest) -> Next<Step> {
    let request = &config.request;
    if !matches!(request.model_id.as_str(), "bs1" | "bs2-pro") {
        return Ok(Step::Unavailable);
    }
    let id = request.control_id.as_str();
    let mut io = Transcript::new(request);
    if request.operation == Operation::Write {
        if request.model_id != "bs2-pro" || device_variant(&mut io)? != "标准版" {
            return Ok(Step::Unavailable);
        }
        if id == "rgb-apply" {
            if !matches!(exchange(&mut io, "rgb-status", 0x45, &[])?.first(), Some(1)) {
                return Ok(Step::Unavailable);
            }
            return lights::apply(&mut io, &config.configuration);
        }
        let value = request.value.as_ref().ok_or(Step::Unavailable)?;
        if id == "smart-light-level" {
            let level = value
                .as_u64()
                .filter(|level| *level <= 4)
                .ok_or(Step::Unavailable)? as u8;
            if !matches!(exchange(&mut io, "rgb-status", 0x45, &[])?.first(), Some(1)) {
                return Ok(Step::Unavailable);
            }
            if level != 0 && !smart(pulse(&mut io)?) {
                return Ok(Step::Unavailable);
            }
            ack(&mut io, "smart-light", 0x44, &[level])?;
            return Ok(Step::Submitted);
        }
        if id == "rgb-enabled" {
            let enabled = value.as_bool().ok_or(Step::Unavailable)?;
            // A zero reply can mean the light is now off. The separate status read confirms it.
            exchange(&mut io, "rgb-toggle", 0x46, &[u8::from(enabled)])?;
            return Ok(Step::Submitted);
        }
        let live = pulse(&mut io)?;
        if let Some(bank) = speed_bank(id) {
            let cap = supply_cap(live).ok_or(Step::Unavailable)?;
            let rpm = value
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .filter(|rpm| *rpm <= cap && GEARS[bank].contains(rpm))
                .ok_or(Step::Unavailable)?;
            if smart(live) {
                return Ok(Step::Unavailable);
            }
            let [low, high] = rpm.to_le_bytes();
            ack(&mut io, "gear-speed", 0x26, &[bank as u8, low, high])?;
            return Ok(Step::Submitted);
        }
        match id {
            "fan-target" => {
                if !running(live) || !smart(live) {
                    return Ok(Step::Unavailable);
                }
                let cap = supply_cap(live).ok_or(Step::Unavailable)?;
                let rpm = value
                    .as_u64()
                    .and_then(|v| u16::try_from(v).ok())
                    .filter(|rpm| (1300..=cap).contains(rpm))
                    .ok_or(Step::Unavailable)?;
                ack(&mut io, "fan", 0x21, &rpm.to_le_bytes())?;
                return Ok(Step::Submitted);
            }
            "cooling-mode" => {
                match value.as_u64() {
                    Some(0) => exit_smart(&mut io, live)?,
                    Some(1) if running(live) && actual(live) > 0 && supply_cap(live).is_some() => {
                        if !smart(live) {
                            let cap = supply_cap(live).ok_or(Step::Unavailable)?;
                            let rpm = (target(live) / 50 * 50).clamp(1300, cap);
                            if !matches!(exchange(&mut io, "smart-start", 0x23, &[])?, [1 | 3, ..])
                            {
                                return Ok(Step::Unavailable);
                            }
                            // Mode activation and its initial target are separate firmware commands.
                            ack(&mut io, "fan", 0x21, &rpm.to_le_bytes())?;
                        }
                    }
                    _ => return Ok(Step::Unavailable),
                }
                return Ok(Step::Submitted);
            }
            "manual-gear" => {
                let level = value
                    .as_u64()
                    .filter(|level| (1..=4).contains(level))
                    .ok_or(Step::Unavailable)? as u8;
                let cap = supply_cap(live).ok_or(Step::Unavailable)?;
                if level
                    > if cap == 2700 {
                        2
                    } else if cap == 3300 {
                        3
                    } else {
                        4
                    }
                {
                    return Ok(Step::Unavailable);
                }
                exit_smart(&mut io, live)?;
                ack(&mut io, "gear", 0x08, &[level])?;
                return Ok(Step::Submitted);
            }
            "auto-start" => {
                let active = value.as_bool().ok_or(Step::Unavailable)?;
                ack(&mut io, "auto-start", 0x0c, &[if active { 1 } else { 2 }])?;
                return Ok(Step::Submitted);
            }
            "smart-stop-mode" => {
                let mode = value
                    .as_u64()
                    .filter(|mode| *mode <= 2)
                    .ok_or(Step::Unavailable)? as u8;
                ack(&mut io, "smart-stop-mode", 0x0d, &[mode])?;
                return Ok(Step::Submitted);
            }
            "gear-light" => {
                let active = value.as_bool().ok_or(Step::Unavailable)?;
                ack(&mut io, "gear-light", 0x48, &[u8::from(active)])?;
                return Ok(Step::Submitted);
            }
            _ => return Ok(Step::Unavailable),
        }
    }
    if id == "actual-rpm" {
        return Ok(Step::value(measured_speed(&mut io, &request.model_id)?));
    }
    if id == "supply-voltage" && request.model_id == "bs2-pro" {
        return Ok(match exchange(&mut io, "supply", 0x07, &[])?.first() {
            Some(1) => Step::value(5),
            Some(2) => Step::value(9),
            Some(3) => Step::value(20),
            _ => Step::Unavailable,
        });
    }
    if id == "variant" && request.model_id == "bs2-pro" {
        return Ok(Step::value(device_variant(&mut io)?));
    }
    if id == "rgb-enabled" {
        if device_variant(&mut io)? != "标准版" {
            return Ok(Step::Unavailable);
        }
        let reply = exchange(&mut io, "rgb-status", 0x45, &[])?;
        return Ok(match reply.first() {
            Some(0) => Step::value(false),
            Some(1) => Step::value(true),
            _ => Step::Unavailable,
        });
    }

    let live = pulse(&mut io)?;
    if let Some(bank) = speed_bank(id) {
        let cap = supply_cap(live).ok_or(Step::Unavailable)?;
        let options: Vec<i32> = GEARS[bank]
            .iter()
            .filter(|&&rpm| rpm <= cap)
            .map(|&rpm| i32::from(rpm))
            .collect();
        // A bank's target is only reported while that bank is active.
        let rpm = i32::from(target(live));
        let selected =
            !smart(live) && usize::from(gear(live)) == bank + 1 && options.contains(&rpm);
        return Ok(Step::Value {
            value: if selected { rpm } else { 0 }.into(),
            options: Some(options),
        });
    }
    Ok(match id {
        "connection" => Step::value(true),
        "operating-state" if request.model_id == "bs2-pro" => Step::value(if !running(live) {
            "待机"
        } else if smart(live) {
            "智能变频"
        } else {
            "固定转速"
        }),
        "running" if request.model_id == "bs1" => Step::value(if actual(live) > 0 {
            "转动中"
        } else {
            "未转动"
        }),
        "cooling-mode" if request.model_id == "bs2-pro" => Step::value(u8::from(smart(live))),
        "cooling-smart" => Step::value(smart(live)),
        "target-rpm" => Step::value(target(live)),
        "fan-target" if running(live) && smart(live) && target(live) == 0 => Step::value(0),
        "fan-target" if (1300..=4000).contains(&target(live)) && target(live) % 50 == 0 => {
            Step::value(target(live))
        }
        "supply-cap" => Step::value(supply_cap(live).ok_or(Step::Unavailable)?),
        "auto-start" => Step::value(live[1] & 2 != 0),
        "smart-stop-mode" if ((live[1] >> 2) & 3) <= 2 => Step::value((live[1] >> 2) & 3),
        "gear-light" => Step::value(live[2] & 1 != 0),
        "manual-gear" => {
            let cap = supply_cap(live).ok_or(Step::Unavailable)?;
            let allowed = if cap == 2700 {
                2
            } else if cap == 3300 {
                3
            } else {
                4
            };
            Step::Value {
                value: gear(live).into(),
                options: Some((1..=allowed).collect()),
            }
        }
        _ => Step::Unavailable,
    })
}

fn hottest(request: &TickRequest) -> Option<(usize, i32)> {
    ["cpuTemperature", "gpuTemperature"]
        .iter()
        .enumerate()
        .filter_map(|(i, id)| Some((i, request.telemetry.get(*id)?.value)))
        .filter(|(_, celsius)| (1..=125).contains(celsius))
        .max_by_key(|&(sensor, temperature)| (temperature, sensor))
}

fn temperature_light(request: &TickRequest) -> Option<TickTarget> {
    if !request.readings.get("rgb-enabled")?.as_bool()? {
        return None;
    }
    let level = if !request.readings.get("cooling-smart")?.as_bool()? {
        0
    } else {
        let (sensor, degrees) = hottest(request)?;
        let (high, upper) = if sensor == 1 { (80, 76) } else { (90, 85) };
        if degrees >= high {
            4
        } else if degrees >= upper {
            3
        } else if degrees >= 60 {
            2
        } else {
            1
        }
    };
    Some(TickTarget {
        control_id: "smart-light-level".into(),
        value: level.into(),
    })
}

pub fn tick(request: &TickRequest) -> Option<TickTarget> {
    if request.model_id != "bs2-pro" {
        return None;
    }
    if request.readings.get("variant")?.as_str()? != "标准版" {
        return None;
    }
    match request.task_id.as_deref() {
        Some("temperature-light") => return temperature_light(request),
        None | Some("default") => {}
        Some(_) => return None,
    }
    let cap = request.readings.get("supply-cap")?.as_i64()?;
    let band = match cap {
        2700 => 0,
        3300 => 1,
        4000 => 2,
        _ => return None,
    };
    let (sensor, temperature) = hottest(request)?;
    let mode = request.readings.get("thermal-mode")?.as_u64()?;
    let rpm_at = |degrees: i32| {
        let position = ((degrees - 30) / 10).clamp(0, 7) as usize;
        let rpm = if mode == 2 {
            request
                .readings
                .get("thermal-curve")?
                .as_array()?
                .get(position)?
                .as_i64()?
        } else {
            *thermal::PROFILES
                .get(mode as usize)?
                .get(band)?
                .get(sensor)?
                .get(position)?
        };
        Some((rpm / 50 * 50).clamp(1300, cap))
    };
    if !request.readings.get("cooling-smart")?.as_bool()? {
        return None;
    }
    let rpm = rpm_at(temperature)?;
    let current = request.readings.get("fan-target")?.as_i64()?;
    if rpm < current && current <= cap && rpm_at(temperature + 2)? >= current {
        return None;
    }
    Some(TickTarget {
        control_id: "fan-target".into(),
        value: rpm.into(),
    })
}

pub fn adapt(request: &ConfiguredRequest) -> Step {
    run(request).unwrap_or_else(|step| step)
}
export_adapter!(adapt, dispatch_configured);
export_tick!(tick);

#[cfg(test)]
mod tests {
    use super::*;

    fn request(control: &str, replies: Vec<Vec<u8>>) -> ConfiguredRequest {
        ConfiguredRequest {
            request: mijia_peripheral_sdk::Request {
                model_id: "bs2-pro".into(),
                hid_product_id: None,
                control_id: control.into(),
                operation: Operation::Read,
                sequence_seed: 0,
                value: None,
                replies,
            },
            configuration: Default::default(),
        }
    }

    #[test]
    fn decodes_pulse_and_rejects_corrupt_frames() {
        let mut frame = vec![0x5a, 0xa5, 0xef, 9, 0x61, 1, 0, 0, 0, 0x34, 8, 0x96];
        let result = adapt(&request("target-rpm", vec![frame.clone()]));
        assert!(matches!(result, Step::Value { value, .. } if value == 2100));
        frame[5] ^= 0xff;
        assert!(matches!(
            adapt(&request("target-rpm", vec![frame])),
            Step::Unavailable
        ));
    }

    #[test]
    fn acknowledges_rgb_shutdown_with_the_device_off_reply() {
        let mut write = request(
            "rgb-enabled",
            vec![vec![], frame(0x09, &[0xff]), vec![], frame(0x46, &[0])],
        );
        write.request.operation = Operation::Write;
        write.request.value = Some(false.into());
        assert!(matches!(adapt(&write), Step::Submitted));
    }

    #[test]
    fn speed_reply_uses_measured_word_and_keeps_true_zero() {
        let zero_while_on = frame(0xef, &[0x60, 0, 0, 0, 0, 0xa0, 0x0f]);
        for speed in [0u16, 2345] {
            let [lo, hi] = speed.to_le_bytes();
            let mut reply = frame(0x22, &[lo, hi, 0xa0, 0x0f]);
            reply.resize(255, 0);
            let req = request(
                "actual-rpm",
                vec![
                    zero_while_on.clone(),
                    vec![],
                    frame(9, &[255]),
                    vec![],
                    reply,
                ],
            );
            assert!(matches!(adapt(&req), Step::Value { value, .. } if value == speed));
        }
        for invalid in [
            frame(0x22, &[1, 2]),
            frame(0xef, &[1, 2, 3, 4]),
            vec![90, 165, 34, 6, 1, 2, 3, 4, 0],
        ] {
            let req = request(
                "actual-rpm",
                vec![
                    zero_while_on.clone(),
                    vec![],
                    frame(9, &[255]),
                    vec![],
                    invalid,
                ],
            );
            assert!(matches!(adapt(&req), Step::Unavailable));
        }
    }

    #[test]
    fn valid_pulse_supplies_actual_rpm_without_sending_a_query() {
        for model in ["bs2-pro", "bs1"] {
            for (flags, actual) in [(0x60, 2300_u16), (0x61, 0)] {
                let [low, high] = actual.to_le_bytes();
                let pulse = frame(0xef, &[flags, 0, 0, low, high, 0x60, 9]);
                let mut read = request("actual-rpm", vec![pulse]);
                read.request.model_id = model.into();
                assert!(matches!(adapt(&read), Step::Value { value, .. } if value == actual));
            }
        }
        let zero_while_on = frame(0xef, &[0x60, 0, 0, 0, 0, 0x60, 9]);
        let read = request("actual-rpm", vec![zero_while_on, vec![], frame(9, &[2])]);
        assert!(matches!(adapt(&read), Step::Value { value, .. } if value == 0));
    }

    #[test]
    fn speed_banks_expose_presets_without_predicting_a_target() {
        for (id, flags, smart_bit, expected, values) in [
            ("gear-1-speed", 98, 0, 0, vec![1300, 1700, 1900]),
            ("gear-2-speed", 98, 0, 2400, vec![2100, 2400, 2700]),
            ("gear-3-speed", 98, 0, 0, vec![2800, 3000, 3300]),
            ("gear-4-speed", 38, 0, 0, vec![]),
            ("gear-2-speed", 98, 1, 0, vec![2100, 2400, 2700]),
        ] {
            let pulse = frame(0xef, &[flags, smart_bit, 0, 0xfc, 8, 0x60, 9]);
            assert!(
                matches!(adapt(&request(id,vec![pulse])), Step::Value {value,options:Some(options)}
                if value==expected && options==values)
            );
        }
    }

    #[test]
    fn speed_write_addresses_selected_bank_and_enforces_supply() {
        let check = |id, rpm: u16, flags, smart_bit| {
            let mut req = request(
                id,
                vec![
                    vec![],
                    frame(9, &[255]),
                    frame(0xef, &[flags, smart_bit, 0, 0xfc, 8, 0x60, 9]),
                ],
            );
            req.request.operation = Operation::Write;
            req.request.value = Some(rpm.into());
            adapt(&req)
        };
        assert!(
            matches!(check("gear-3-speed",3300,98,0), Step::GattExchange {channel,data,..}
            if channel=="gear-speed-send" && data==frame(0x26,&[2,0xe4,0x0c]))
        );
        for (id, rpm, flags, smart_bit) in [
            ("gear-4-speed", 4000, 38, 0),
            ("gear-1-speed", 2400, 96, 0),
            ("gear-1-speed", 0, 96, 0),
            ("gear-1-speed", 1700, 96, 1),
        ] {
            assert!(matches!(check(id, rpm, flags, smart_bit), Step::Unavailable));
        }
    }

    #[test]
    fn reports_only_supported_input_voltages() {
        for (code, volts) in [(1, 5), (2, 9), (3, 20)] {
            let result = adapt(&request(
                "supply-voltage",
                vec![vec![], frame(0x07, &[code])],
            ));
            assert!(matches!(result, Step::Value { value, .. } if value == volts));
        }
        assert!(matches!(
            adapt(&request("supply-voltage", vec![vec![], frame(0x07, &[4])])),
            Step::Unavailable
        ));
    }

    #[test]
    fn temperature_curve_respects_supply_limit_and_requires_live_temperature() {
        let mut request: TickRequest = serde_json::from_value(serde_json::json!({
            "modelId": "bs2-pro",
            "readings": {
                "variant": "标准版", "supply-cap": 2700, "cooling-smart": true,
                "fan-target": 2400, "thermal-mode": 2,
                "thermal-curve": [1300, 1700, 2100, 2400, 2700, 3000, 3300, 4000]
            },
            "telemetry": {}
        }))
        .unwrap();
        assert!(tick(&request).is_none());
        request.telemetry.insert(
            "cpuTemperature".into(),
            mijia_peripheral_sdk::TelemetrySample {
                value: 90,
                sampled_at: 0,
                unit: "°C".into(),
                source: "mock".into(),
            },
        );
        let target = tick(&request).unwrap();
        assert_eq!(target.control_id, "fan-target");
        assert_eq!(target.value, 2700);
        request.readings.insert("fan-target".into(), 0.into());
        assert_eq!(tick(&request).unwrap().value, 2700);
        request
            .readings
            .insert("cooling-smart".into(), false.into());
        assert!(tick(&request).is_none());
    }

    #[test]
    fn smart_zero_target_can_start_only_while_the_cooler_is_on() {
        for (flags, mode, accepted) in [(0x60, 1, true), (0x61, 1, false), (0x60, 0, false)] {
            let pulse = frame(0xef, &[flags, mode, 0, 0, 0, 0, 0]);
            let read = request("fan-target", vec![pulse.clone()]);
            assert_eq!(
                matches!(adapt(&read), Step::Value { value, .. } if value == 0),
                accepted
            );
            let mut write = request("fan-target", vec![vec![], frame(9, &[0xff]), pulse]);
            write.request.operation = Operation::Write;
            write.request.value = Some(2300.into());
            assert_eq!(
                matches!(adapt(&write), Step::GattExchange { channel, data, .. }
                if channel == "fan-send" && data == frame(0x21, &2300u16.to_le_bytes())),
                accepted
            );
            write.request.value = Some(0.into());
            assert!(matches!(adapt(&write), Step::Unavailable));
        }
    }

    #[test]
    fn light_bands_match_preview_and_only_use_current_samples() {
        let mut tick: TickRequest = serde_json::from_value(serde_json::json!({
            "modelId":"bs2-pro", "taskId":"temperature-light",
            "readings":{"variant":"标准版","rgb-enabled":true,"cooling-smart":true}, "telemetry":{}
        }))
        .unwrap();
        assert!(super::tick(&tick).is_none());
        for (cpu, gpu, expected) in [
            (59, 60, 2),
            (85, 80, 3),
            (80, 80, 4),
            (90, 0, 4),
            (60, 59, 2),
            (59, 0, 1),
        ] {
            for (id, value) in [("cpuTemperature", cpu), ("gpuTemperature", gpu)] {
                tick.telemetry.insert(
                    id.into(),
                    mijia_peripheral_sdk::TelemetrySample {
                        value,
                        sampled_at: 0,
                        unit: "°C".into(),
                        source: "mock".into(),
                    },
                );
            }
            assert_eq!(super::tick(&tick).unwrap().value, expected);
        }
        tick.telemetry.clear();
        tick.readings.insert("cooling-smart".into(), false.into());
        assert_eq!(super::tick(&tick).unwrap().value, 0);
        tick.readings.insert("rgb-enabled".into(), false.into());
        assert!(super::tick(&tick).is_none());
    }

    #[test]
    fn mode_selection_checks_running_state_and_acknowledgement() {
        for (flags, rpm, response, accepted) in [
            (0x60, 2300u16, 1, true),
            (0x60, 2300, 0, false),
            (0x61, 2300, 1, false),
            (0x60, 0, 1, false),
            (0x00, 2300, 1, false),
        ] {
            let [low, high] = rpm.to_le_bytes();
            let mut write = request(
                "cooling-mode",
                vec![
                    vec![],
                    frame(0x09, &[0xff]),
                    frame(0xef, &[flags, 0, 0, low, high, low, high]),
                    vec![],
                    frame(0x23, &[response]),
                    vec![],
                    frame(0x21, &[1]),
                ],
            );
            write.request.operation = Operation::Write;
            write.request.value = Some(1.into());
            assert_eq!(matches!(adapt(&write), Step::Submitted), accepted);
        }
    }

    #[test]
    fn fixed_mode_finishes_after_the_stop_reply() {
        let mut write = request(
            "cooling-mode",
            vec![
                vec![],
                frame(0x09, &[0xff]),
                frame(0xef, &[0x60, 1, 0, 0xf0, 8, 0xf0, 8]),
                vec![],
                frame(0x24, &[1]),
            ],
        );
        write.request.operation = Operation::Write;
        write.request.value = Some(0.into());
        assert!(matches!(adapt(&write), Step::Submitted));
    }

    #[test]
    fn bs1_keeps_its_read_only_running_status() {
        for (rpm, label) in [(0u16, "未转动"), (2300, "转动中")] {
            let [low, high] = rpm.to_le_bytes();
            let mut read = request("running", vec![frame(0xef, &[0, 0, 0, low, high, 0, 0])]);
            read.request.model_id = "bs1".into();
            assert!(matches!(adapt(&read), Step::Value { value, .. } if value == label));
            read.request.operation = Operation::Write;
            assert!(matches!(adapt(&read), Step::Unavailable));
        }
    }

    #[test]
    fn identifies_eva_and_accepts_no_write_controls() {
        let read = request("variant", vec![vec![], vec![0x5a, 0xa5, 9, 3, 2, 0x0e]]);
        assert!(matches!(adapt(&read), Step::Value { value, .. } if value == "EVA"));
        let mut write = request("fan-target", vec![vec![], vec![0x5a, 0xa5, 9, 3, 2, 0x0e]]);
        write.request.value = Some(2300.into());
        write.request.operation = Operation::Write;
        assert!(matches!(adapt(&write), Step::Unavailable));
    }

    #[test]
    fn uses_valid_gpu_temperature_when_cpu_telemetry_is_absent() {
        assert!(matches!(
            adapt(&request(
                "cpu-temperature",
                vec![frame(0xef, &[0x60, 1, 0, 0x34, 8, 0x34, 8])]
            )),
            Step::Unavailable
        ));
        let sample = |value| mijia_peripheral_sdk::TelemetrySample {
            value,
            sampled_at: 0,
            unit: "°C".into(),
            source: "nvml".into(),
        };
        let mut smart: TickRequest = serde_json::from_value(serde_json::json!({
            "modelId": "bs2-pro",
            "readings": {
                "variant": "标准版", "supply-cap": 4000, "cooling-smart": true,
                "fan-target": 0, "thermal-mode": 0
            },
            "telemetry": {}
        }))
        .unwrap();
        assert!(tick(&smart).is_none());
        smart.telemetry.insert("gpuTemperature".into(), sample(41));
        assert_eq!(tick(&smart).unwrap().value, 1300);
        smart.telemetry.insert("cpuTemperature".into(), sample(62));
        assert_eq!(tick(&smart).unwrap().value, 2100);

        let mut light: TickRequest = serde_json::from_value(serde_json::json!({
            "modelId": "bs2-pro",
            "taskId": "temperature-light",
            "readings": { "variant": "标准版", "rgb-enabled": true, "cooling-smart": true },
            "telemetry": {}
        }))
        .unwrap();
        light.telemetry.insert("gpuTemperature".into(), sample(76));
        assert_eq!(tick(&light).unwrap().value, 3);
    }
}
