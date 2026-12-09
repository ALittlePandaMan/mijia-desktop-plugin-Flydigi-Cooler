use super::ack;
use mijia_peripheral_sdk::{Next, Step, Transcript};
use serde_json::Value;
use std::collections::BTreeMap;

fn parse_color(value: &Value) -> Option<[u8; 3]> {
    let text = value.as_str()?.strip_prefix('#')?;
    if text.len() != 6 || !text.is_ascii() {
        return None;
    }
    Some([
        u8::from_str_radix(&text[0..2], 16).ok()?,
        u8::from_str_radix(&text[2..4], 16).ok()?,
        u8::from_str_radix(&text[4..6], 16).ok()?,
    ])
}

fn encode(fields: &BTreeMap<String, Value>) -> Option<[u8; 306]> {
    let brightness = fields
        .get("rgb-brightness")?
        .as_u64()
        .filter(|brightness| *brightness <= 100)? as u8;
    let speed = fields
        .get("rgb-speed")?
        .as_u64()
        .filter(|speed| matches!(speed, 5 | 10 | 15))? as u8;
    let mode = fields.get("rgb-effect")?.as_u64()?;
    let colors = match mode {
        0 => vec![parse_color(fields.get("rgb-color")?)?],
        4 => vec![
            [0, 0, 255],
            [0, 127, 127],
            [0, 255, 0],
            [127, 127, 0],
            [255, 0, 0],
            [127, 0, 127],
        ],
        1..=3 => {
            let (key, maximum) = match mode {
                1 => ("rgb-colors", 3),
                2 => ("rgb-rotate-colors", 6),
                _ => ("rgb-breathe-colors", 5),
            };
            let list = fields.get(key)?.as_array()?;
            if !(1..=maximum).contains(&list.len()) {
                return None;
            }
            list.iter().map(parse_color).collect::<Option<Vec<_>>>()?
        }
        _ => return None,
    };
    let mut data = [0u8; 306];
    let loop_end = match mode {
        0 | 1 => 0,
        2 | 4 => 5,
        3 => colors.len() * 2 - 1,
        _ => return None,
    };
    data[0..6].copy_from_slice(&[0, 2, 0, loop_end as u8, speed, brightness]);
    for led in 0..6 {
        for index in 0..=loop_end {
            let rgb = match mode {
                0 => colors[0],
                1 => colors[led % colors.len()],
                2 => colors.get((led + index) % 6).copied().unwrap_or([0; 3]),
                3 if index % 2 == 1 => colors[index / 2],
                4 => colors[(index + led % 3) % 6],
                _ => [0; 3],
            };
            let offset = 6 + (led * 10 + index) * 3;
            data[offset..offset + 3].copy_from_slice(&rgb);
        }
    }
    Some(data)
}

pub(super) fn apply(io: &mut Transcript<'_>, fields: &BTreeMap<String, Value>) -> Next<Step> {
    let rgb = encode(fields).ok_or(Step::Unavailable)?;
    ack(io, "rgb-prepare", 0x41, &[])?;
    for (index, chunk) in rgb.chunks(10).enumerate() {
        let mut data = [0u8; 11];
        data[0] = index as u8;
        data[1..1 + chunk.len()].copy_from_slice(chunk);
        ack(io, "rgb-chunk", 0x47, &data)?;
    }
    ack(io, "rgb-finish", 0x43, &[])?;
    Ok(Step::Submitted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_static_colors_per_led_and_limits_effects_to_supported_frames() {
        let config = BTreeMap::from([
            ("rgb-brightness".into(), 80.into()),
            ("rgb-speed".into(), 15.into()),
            ("rgb-effect".into(), 1.into()),
            (
                "rgb-colors".into(),
                serde_json::json!(["#ff0000", "#0000ff"]),
            ),
        ]);
        let bytes = encode(&config).unwrap();
        assert_eq!(&bytes[..6], &[0, 2, 0, 0, 15, 80]);
        assert_eq!(&bytes[6..9], &[255, 0, 0]);
        assert_eq!(&bytes[36..39], &[0, 0, 255]);
        assert_eq!(bytes.chunks(10).count(), 31);
    }

    #[test]
    fn streams_the_fixed_palette_without_local_colors() {
        let config = BTreeMap::from([
            ("rgb-brightness".into(), 80.into()),
            ("rgb-speed".into(), 5.into()),
            ("rgb-effect".into(), 4.into()),
        ]);
        let bytes = encode(&config).unwrap();
        assert_eq!(&bytes[..6], &[0, 2, 0, 5, 5, 80]);
        assert_eq!(&bytes[6..12], &[0, 0, 255, 0, 127, 127]);
        assert_eq!(&bytes[36..39], &[0, 127, 127]);
    }
}
