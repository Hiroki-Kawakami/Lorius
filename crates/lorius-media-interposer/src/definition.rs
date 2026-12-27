/*
 * SPDX-License-Identifier: MIT
 * Copyright (c) 2026 Hiroki Kawakami
 */

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::{Channel, ClockId, Error, Result, SampleFormat, VideoFormat};

/// A lowercase hyphenated UUID.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FlowId(String);

impl FlowId {
    pub fn random() -> Self {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).expect("OS random source");
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Self(format!(
            "{}-{}-{}-{}-{}",
            &hex[0..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..32]
        ))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for FlowId {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        let valid = s.len() == 36
            && s.char_indices().all(|(i, c)| match i {
                8 | 13 | 18 | 23 => c == '-',
                _ => c.is_ascii_digit() || ('a'..='f').contains(&c),
            });
        if valid {
            Ok(Self(s.to_owned()))
        } else {
            Err(Error::InvalidFlowId(s.to_owned()))
        }
    }
}

impl TryFrom<String> for FlowId {
    type Error = Error;

    fn try_from(s: String) -> Result<Self> {
        s.parse()
    }
}

impl From<FlowId> for String {
    fn from(id: FlowId) -> Self {
        id.0
    }
}

impl fmt::Display for FlowId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowDefinition {
    pub id: FlowId,
    pub kind: FlowKind,
    pub storage: Storage,
    /// How many grains a reader may hold: grain `i` must be returned before the writer commits
    /// grain `i + max_hold`. Readers that hold longer are detached. 0 for audio, which is copied.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub max_hold: u32,
    /// How many grains before the latest can be read too. 0 for audio, which has
    /// [its own](AudioFlow::history).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub history: u32,
    #[serde(default)]
    pub index: IndexMode,
    /// The clock of the times that grains or samples have. Without one, they have no times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<ClockId>,
    /// Grains a second, for readers to know. `None` where they come at no fixed rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grain_rate: Option<Rational>,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum FlowKind {
    Video(VideoFormat),
    Data { grain_size: u32 },
    Audio(AudioFlow),
}

/// Sound, read and written by samples rather than grains. An index counts samples of one
/// channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioFlow {
    /// Samples a second.
    pub sample_rate: u32,
    pub channels: u32,
    /// What each channel is for, where that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Vec<Channel>>,
    pub format: SampleFormat,
    /// How many of the latest samples can be read at least.
    pub history: u32,
    /// How many samples can be written at once.
    pub max_write: u32,
}

impl AudioFlow {
    fn validate(&self) -> Result<()> {
        let err = |msg: &str| Err(Error::InvalidDefinition(msg.to_owned()));
        if self.sample_rate == 0 || self.channels == 0 {
            return err("sample_rate and channels must be above 0");
        }
        if self.history == 0 || self.max_write == 0 {
            return err("history and max_write must be above 0");
        }
        if let Some(layout) = &self.layout
            && layout.len() != self.channels as usize
        {
            return err("layout must tell of each channel");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rational {
    pub numerator: u32,
    pub denominator: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Storage {
    Host,
    Gpu,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexMode {
    /// Indexes count grains as the writer numbers them; they carry no time.
    #[default]
    Sequential,
}

impl FlowDefinition {
    pub fn validate(&self) -> Result<()> {
        let err = |msg: &str| Err(Error::InvalidDefinition(msg.to_owned()));
        if self
            .clock
            .as_ref()
            .is_some_and(|clock| clock.as_str().is_empty())
        {
            return err("clock must have a name");
        }
        match &self.kind {
            FlowKind::Audio(audio) => {
                if self.storage == Storage::Gpu {
                    return err("gpu storage requires a video flow");
                }
                if self.max_hold != 0 || self.history != 0 || self.grain_rate.is_some() {
                    return err("max_hold, history and grain_rate are for flows of grains");
                }
                return audio.validate();
            }
            FlowKind::Video(format) => format.validate()?,
            FlowKind::Data { grain_size: 0 } => return err("grain_size must be non-zero"),
            FlowKind::Data { .. } if self.storage == Storage::Gpu => {
                return err("gpu storage requires a video flow");
            }
            FlowKind::Data { .. } => {}
        }
        if let Some(rate) = self.grain_rate
            && (rate.numerator == 0 || rate.denominator == 0)
        {
            return err("grain_rate must be above 0");
        }
        if self.max_hold == 0 {
            return err("max_hold must be above 0");
        }
        if self.slots().is_none() {
            return err("max_hold and history are too large");
        }
        Ok(())
    }

    /// Grains in the ring: one being written, those before it that may be held, and those before
    /// that to be read.
    pub(crate) fn slots(&self) -> Option<u32> {
        self.max_hold.checked_add(self.history)?.checked_add(1)
    }

    pub(crate) fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("definition serializes")
    }

    pub(crate) fn from_json(json: &str) -> Result<Self> {
        let definition: Self =
            serde_json::from_str(json).map_err(|e| Error::InvalidDefinition(e.to_string()))?;
        definition.validate()?;
        Ok(definition)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Alpha, ChromaSiting, ColorSpace, PixelFormat, Yuv, YuvMatrix, YuvRange};

    const FULL_HD: VideoFormat = VideoFormat {
        width: 1920,
        height: 1080,
        pixel_format: PixelFormat::Rgba8,
        alpha: Alpha::Straight,
        color: ColorSpace::SRGB,
        yuv: None,
    };

    fn video() -> FlowDefinition {
        FlowDefinition {
            id: FlowId::random(),
            kind: FlowKind::Video(FULL_HD),
            storage: Storage::Gpu,
            max_hold: 2,
            history: 4,
            index: IndexMode::Sequential,
            clock: Some(ClockId::Host),
            grain_rate: Some(Rational {
                numerator: 60_000,
                denominator: 1001,
            }),
        }
    }

    #[test]
    fn json_shape_of_audio() {
        let json = r#"{
            "id": "01234567-89ab-4def-8123-456789abcdef",
            "kind": {
                "type": "audio",
                "sample_rate": 48000,
                "channels": 2,
                "layout": ["left", "right"],
                "format": "s24",
                "history": 48000,
                "max_write": 4800
            },
            "storage": "host",
            "clock": "studio"
        }"#;
        let definition = FlowDefinition::from_json(json).unwrap();
        let audio = AudioFlow {
            sample_rate: 48_000,
            channels: 2,
            layout: Some(vec![Channel::Left, Channel::Right]),
            format: SampleFormat::S24,
            history: 48_000,
            max_write: 4_800,
        };
        assert_eq!(definition.kind, FlowKind::Audio(audio));
        assert_eq!(definition.clock, Some(ClockId::Named("studio".into())));
        let again = FlowDefinition::from_json(&definition.to_json());
        assert_eq!(again.unwrap(), definition);
        for (from, to) in [
            (r#""channels": 2"#, r#""channels": 3"#),
            (r#""history": 48000"#, r#""history": 0"#),
            (r#""max_write": 4800"#, r#""max_write": 0"#),
            (r#""storage": "host""#, r#""storage": "gpu""#),
            (r#""storage""#, r#""max_hold": 2, "storage""#),
            (r#""storage""#, r#""history": 2, "storage""#),
            ("studio", ""),
        ] {
            let json = json.replace(from, to);
            assert!(FlowDefinition::from_json(&json).is_err(), "{to}");
        }
    }

    #[test]
    fn random_ids_are_version_4_uuids() {
        let id = FlowId::random();
        assert_eq!(id.as_str().parse::<FlowId>().unwrap(), id);
        assert_eq!(&id.as_str()[14..15], "4");
        assert!("89ab".contains(&id.as_str()[19..20]));
        assert_ne!(FlowId::random(), id);
    }

    #[test]
    fn ids_must_be_lowercase_hyphenated_uuids() {
        for bad in [
            "",
            "../../etc",
            "0123456789abcdef0123456789abcdef0123",
            "01234567-89AB-4DEF-8123-456789abcdef",
            "01234567-89ab-4def-8123-456789abcde",
        ] {
            assert!(bad.parse::<FlowId>().is_err(), "{bad}");
        }
        assert!(
            "01234567-89ab-4def-8123-456789abcdef"
                .parse::<FlowId>()
                .is_ok()
        );
    }

    #[test]
    fn json_round_trips() {
        let definition = video();
        assert_eq!(
            FlowDefinition::from_json(&definition.to_json()).unwrap(),
            definition
        );
    }

    #[test]
    fn json_shape() {
        let json = r#"{
            "id": "01234567-89ab-4def-8123-456789abcdef",
            "kind": { "type": "data", "grain_size": 64 },
            "storage": "host",
            "max_hold": 2
        }"#;
        let definition = FlowDefinition::from_json(json).unwrap();
        assert_eq!(definition.kind, FlowKind::Data { grain_size: 64 });
        assert_eq!(definition.index, IndexMode::Sequential);
        assert!(
            FlowDefinition::from_json(
                &json.replace("\"max_hold\": 2", "\"max_hold\": 2, \"x\": 1")
            )
            .is_err()
        );
        assert!(
            FlowDefinition::from_json(&json.replace("\"max_hold\": 2", "\"other\": 2")).is_err()
        );
    }

    #[test]
    fn json_shape_of_video() {
        let json = r#"{
            "id": "01234567-89ab-4def-8123-456789abcdef",
            "kind": {
                "type": "video",
                "width": 1920,
                "height": 1080,
                "pixel_format": "nv12",
                "alpha": "opaque",
                "color": { "primaries": "bt709", "transfer": "bt709" },
                "yuv": { "matrix": "bt709", "range": "limited", "siting": "left" }
            },
            "storage": "gpu",
            "max_hold": 3,
            "grain_rate": { "numerator": 50, "denominator": 1 }
        }"#;
        let definition = FlowDefinition::from_json(json).unwrap();
        let format = VideoFormat {
            pixel_format: PixelFormat::Nv12,
            alpha: Alpha::Opaque,
            color: ColorSpace::BT709,
            yuv: Some(Yuv {
                matrix: YuvMatrix::Bt709,
                range: YuvRange::Limited,
                siting: ChromaSiting::Left,
            }),
            ..FULL_HD
        };
        assert_eq!(definition.kind, FlowKind::Video(format));
        assert!(FlowDefinition::from_json(&json.replace("\"alpha\"", "\"x\"")).is_err());
    }

    #[test]
    fn rejects_invalid_definitions() {
        let mut d = video();
        d.kind = FlowKind::Video(VideoFormat {
            width: 0,
            ..FULL_HD
        });
        assert!(d.validate().is_err());

        let mut d = video();
        d.grain_rate = Some(Rational {
            numerator: 60,
            denominator: 0,
        });
        assert!(d.validate().is_err());

        let mut d = video();
        d.max_hold = 0;
        assert!(d.validate().is_err());

        let mut d = video();
        d.history = u32::MAX - 1;
        assert!(d.validate().is_err());

        let mut d = video();
        d.kind = FlowKind::Data { grain_size: 0 };
        d.storage = Storage::Host;
        assert!(d.validate().is_err());

        let mut d = video();
        d.kind = FlowKind::Data { grain_size: 16 };
        assert!(d.validate().is_err());

        assert!(video().validate().is_ok());
    }
}
