//! Package versions and protocol versions evolve independently.
use harness_core::contract::{self, Requirements};
use serde_json::{Value, json};

pub const OMWSE_VERSION: u8 = 1;
pub const OMWSE_SERVICE: &str = "harness.chat";

const REQUIRED: Requirements<'static> = Requirements {
    major: 1,
    min_minor: 1,
    required: &[
        "dialogue.adapter",
        "memory.checkpoints",
        "social.observations",
        "tools.scoped",
        "checks.approach",
        "models.litellm",
        "models.mock",
        #[cfg(feature = "microphone")]
        "audio.capture",
    ],
};

pub fn check() -> Result<(), contract::Incompatible<'static>> {
    contract::current().check(REQUIRED)
}

/// Describe linked code and supported protocols without probing the host.
pub fn report() -> Value {
    json!({
        "connector": env!("CARGO_PKG_VERSION"),
        "core": { "package": contract::PACKAGE_VERSION, "api": contract::current() },
        "requires": { "major": REQUIRED.major, "min_minor": REQUIRED.min_minor,
                      "features": REQUIRED.required },
        "omwse": { "version": OMWSE_VERSION, "service": OMWSE_SERVICE, "actions": false }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use contract::Incompatible;

    #[test]
    fn exact_minimum_and_additive_versions_are_supported() {
        check().unwrap();
        let mut api = contract::Contract {
            major: REQUIRED.major,
            minor: REQUIRED.min_minor,
            features: REQUIRED.required.iter().map(|s| s.to_string()).collect(),
        };
        assert_eq!(api.check(REQUIRED), Ok(()));
        api.minor += 1;
        api.features.insert("extra".into());
        assert_eq!(api.check(REQUIRED), Ok(()));
        api.major += 1;
        assert_eq!(api.check(REQUIRED), Err(Incompatible::Major));
    }

    #[test]
    fn all_required_capabilities_must_be_present() {
        for &name in REQUIRED.required {
            let mut api = contract::current();
            assert!(api.features.remove(name));
            assert_eq!(api.check(REQUIRED), Err(Incompatible::Missing(name)));
        }
        assert_eq!(
            REQUIRED.required.contains(&"audio.capture"),
            cfg!(feature = "microphone")
        );
    }
}
