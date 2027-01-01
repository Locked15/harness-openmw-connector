//! Untrusted UI values may select a host-approved profile, never a path or a key.
use crate::{
    providers::{Models, Profile, Provider},
    replay::{self, Result},
};
use std::{
    collections::HashMap,
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Eq, PartialEq)]
pub(super) struct Facts {
    pub actor: String,
    pub intelligence: i16,
    pub resistance: i16,
    pub busy: bool,
    pub duty: bool,
    pub favor: bool,
    pub theft: bool,
    pub sneak: i16,
    pub combat: Option<[i16; 2]>,
    pub smith: bool,
}
impl Facts {
    fn parse(value: &str) -> Option<Self> {
        let fields: Vec<_> = value.split(',').collect();
        let [
            name,
            intelligence,
            resistance,
            busy,
            duty,
            favor,
            theft,
            sneak,
            extra @ ..,
        ] = fields.as_slice()
        else {
            return None;
        };
        let actor = super::decode(name, 128)?;
        if actor.is_empty() || actor.chars().any(char::is_control) {
            return None;
        }
        let bit = |v: &str| match v {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        };
        let (combat, smith) = match extra {
            [] => (None, false),
            [axe, strength, smith] => (
                Some([axe.parse().ok()?, strength.parse().ok()?]),
                bit(smith)?,
            ),
            _ => return None,
        };
        Some(Self {
            combat,
            smith,
            actor,
            intelligence: intelligence.parse().ok()?,
            resistance: resistance.parse().ok()?,
            busy: bit(busy)?,
            duty: bit(duty)?,
            favor: bit(favor)?,
            theft: bit(theft)?,
            sneak: sneak.parse().ok()?,
        })
    }
}

#[derive(Clone, Eq, PartialEq)]
pub(super) struct Settings {
    pub(super) field: bool,
    pub(super) observations: Option<super::witness::Observations>,
    pub(super) facts: Option<Facts>,
    pub(super) axes: Option<u8>,
    pub(super) outfit: Option<String>,
    pub(super) style: Option<[i16; 4]>,
    pub(super) balmora: bool,
    offline: bool,
    alias: String,
    pub(super) english: bool,
    models: [String; 10],
    speech_enabled: bool,
    pub(super) rewrite: bool,
    pub(super) ai_drafts: bool,
}

fn flag(value: &str, default: bool) -> Option<bool> {
    match value {
        "" => Some(default),
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

fn identifier(value: &str) -> bool {
    value.len() <= 256
        && value.bytes().all(|b| b.is_ascii_graphic())
        && !value.contains("://")
        && !value.to_ascii_lowercase().contains("sk-")
}

fn trusted_file(path: &Path) -> bool {
    path.is_absolute()
        && !path.components().any(|c| c == Component::ParentDir)
        && path.ancestors().all(|part| {
            let Ok(meta) = part.symlink_metadata() else {
                return false;
            };
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return false;
                }
            }
            if part == path {
                meta.is_file()
            } else {
                meta.is_dir()
            }
        })
}

impl Settings {
    pub(super) fn parse(s: &str) -> Option<Self> {
        if !s.is_ascii() || s.len() > 2700 {
            return None;
        }
        let mut fields: Vec<_> = s.split('|').collect();
        let facts = if fields.len() == 19 {
            let last = fields.pop()?;
            if last.is_empty() {
                None
            } else {
                Some(Facts::parse(last)?)
            }
        } else {
            None
        };
        let (style, balmora) = match fields.as_slice() {
            [base @ .., stats, route] if base.len() == 16 => {
                let style = if stats.is_empty() {
                    None
                } else {
                    Some(
                        stats
                            .split(',')
                            .map(str::parse::<i16>)
                            .collect::<std::result::Result<Vec<_>, _>>()
                            .ok()?
                            .try_into()
                            .ok()?,
                    )
                };
                (style, flag(route, false)?)
            }
            _ if fields.len() == 16 => (None, false),
            _ => return None,
        };
        let alias = fields[1];
        if alias.len() > 96
            || !identifier(alias)
            || alias.starts_with('.')
            || alias.contains("..")
            || !alias
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
            || !fields[3..13].iter().all(|s| identifier(s))
        {
            return None;
        }
        Some(Self {
            facts,
            field: false,
            observations: None,
            axes: None,
            outfit: None,
            style,
            balmora,
            offline: match fields[0] {
                "auto" => false,
                "offline" => true,
                _ => return None,
            },
            alias: alias.to_owned(),
            english: match fields[2] {
                "ru" => false,
                "en" => true,
                _ => return None,
            },
            models: std::array::from_fn(|i| fields[3 + i].to_owned()),
            speech_enabled: flag(fields[13], false)?,
            rewrite: flag(fields[14], false)?,
            ai_drafts: flag(fields[15], true)?,
        })
    }

    fn resolve(&self, default: &Path, allowlist: Option<&str>) -> Option<PathBuf> {
        let path = if self.alias.is_empty() || default.file_stem()?.to_str() == Some(&self.alias) {
            default.to_owned()
        } else {
            let mut profiles: HashMap<String, PathBuf> = serde_json::from_str(allowlist?).ok()?;
            profiles.remove(&self.alias)?
        };
        trusted_file(&path).then_some(path)
    }

    fn apply(&self, models: &mut Models) {
        let [
            chat,
            player,
            master,
            director,
            target,
            summary,
            stt,
            tts,
            voice,
            embed,
        ] = &self.models;
        for (slot, value) in [
            (&mut models.chat, chat),
            (&mut models.target, target),
            (&mut models.summary, summary),
            (&mut models.stt, stt),
            (&mut models.tts, tts),
            (&mut models.voice, voice),
        ] {
            if !value.is_empty() {
                slot.clone_from(value)
            }
        }
        for (slot, value) in [
            (&mut models.player_character, player),
            (&mut models.game_master, master),
            (&mut models.director, director),
            (&mut models.embed, embed),
        ] {
            if !value.is_empty() {
                *slot = Some(value.clone())
            }
        }
        models.speech_enabled = self.speech_enabled;
    }

    pub(super) fn allows_rewrite(&self) -> bool {
        self.rewrite && !self.offline
    }

    pub(super) fn provider(&self, default: &Path, live: bool) -> Result<Provider> {
        if !live || self.offline {
            return Ok(Provider::new(Profile::parse(replay::PROFILE)?, false)?);
        }
        let profiles = std::env::var("OMWSE_PROFILES_JSON").ok();
        let path = self
            .resolve(default, profiles.as_deref())
            .ok_or("unapproved profile")?;
        let mut profile = Profile::parse(&fs::read_to_string(path)?)?;
        self.apply(&mut profile.models);
        Ok(Provider::new(profile, true)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const BASE: &str = "auto||ru|||||||||||||";

    #[test]
    fn exact_shape_and_overrides() {
        let s = Settings::parse(BASE).unwrap();
        assert!(!s.english && !s.speech_enabled && !s.rewrite && s.ai_drafts);
        let s =
            Settings::parse("auto|server|en|org/model:7b|p|g|d|t|s|in|out|voice|e|1|1|0").unwrap();
        assert!(s.english && s.rewrite && !s.ai_drafts);
        let mut profile = Profile::parse(replay::PROFILE).unwrap();
        s.apply(&mut profile.models);
        assert_eq!(profile.models.chat, "org/model:7b");
        assert_eq!(profile.models.player_character.as_deref(), Some("p"));
        assert_eq!(profile.models.embed.as_deref(), Some("e"));
        assert!(profile.models.speech_enabled);
        for bad in [
            "sk-token",
            "SK-token",
            "https://host",
            "two words",
            "a\nb",
            "ü",
            &"x".repeat(257),
        ] {
            assert!(Settings::parse(&BASE.replace("ru|", &format!("ru|{bad}"))).is_none());
        }
        for bad in [
            "auto|../x|ru",
            "auto|a/b|ru",
            "auto|a\\b|ru",
            "live||ru",
            "auto||fr",
        ] {
            assert!(Settings::parse(&BASE.replace("auto||ru", bad)).is_none());
        }
        assert!(Settings::parse(&format!("{BASE}|")).is_none());
        assert!(Settings::parse(&format!("{BASE}2")).is_none());
    }

    #[test]
    fn only_host_paths_and_explicit_live() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().canonicalize().unwrap().join("main.toml");
        fs::write(&path, replay::PROFILE).unwrap();
        let named = |name: &str| {
            Settings::parse(&BASE.replace("auto||", &format!("auto|{name}|"))).unwrap()
        };
        assert_eq!(named("").resolve(&path, None), Some(path.clone()));
        assert_eq!(named("main").resolve(&path, None), Some(path.clone()));
        let other = named("other");
        assert!(other.resolve(&path, None).is_none());
        assert!(
            other
                .resolve(&path, Some(r#"{"other":"local.toml"}"#))
                .is_none()
        );
        let approved = serde_json::json!({"other":path}).to_string();
        assert_eq!(other.resolve(&path, Some(&approved)), Some(path.clone()));
        #[cfg(unix)]
        {
            let link = path.with_extension("alias");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(named("").resolve(&link, None).is_none());
        }
        assert!(matches!(
            other.provider(Path::new("missing"), false),
            Ok(Provider::Mock(_))
        ));
        let offline = Settings::parse(&BASE.replace("auto", "offline")).unwrap();
        assert!(matches!(
            offline.provider(Path::new("missing"), true),
            Ok(Provider::Mock(_))
        ));
    }
}
