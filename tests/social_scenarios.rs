//! Connector-level social cases. No test here claims engine execution or payment.
use harness::{
    connectors::morrowind::{
        appearance::{Attitude, Coverage, Item, assess},
        negotiation::{Approach, Encounter, Evidence, Speaker},
    },
    memory::Memory,
    services::social::{Content, EventRef, EventV1, Review, Sense, Social, Verification, Version},
};

fn speaker(skill: i16) -> Speaker {
    Speaker {
        speech: skill,
        personality: 50,
        intelligence: 50,
        reputation: 0,
        appearance: 0,
    }
}
fn encounter(approach: Approach) -> Encounter {
    Encounter {
        actor: "guide".into(),
        scene: "harbor".into(),
        player: speaker(50),
        companion: None,
        companion_agrees: false,
        disposition: 50,
        resistance: 50,
        suspicious: false,
        trust: 0,
        evidence: Evidence::Unverified,
        approach,
        service: true,
        argument: 0,
        roll: 51,
    }
}
fn gear(slot: u8, id: &str) -> Item {
    Item {
        slot,
        id: id.into(),
        value: 5000,
        power: 100,
        condition: 100,
    }
}
#[test]
fn authority_is_not_a_mandate() {
    let mut e = encounter(Approach::Authority);
    e.roll = 1;
    e.player = speaker(100);
    e.argument = 5;
    assert_eq!(e.evaluate().unwrap().line, "social.need_proof");
    e.evidence = Evidence::Contradicted;
    assert_eq!(e.evaluate().unwrap().line, "social.contradiction");
    e.evidence = Evidence::Corroborated;
    assert_eq!(e.evaluate().unwrap().line, "social.native_offer");
}

#[test]
fn bargaining_checks_willingness_without_setting_price() {
    let mut e = encounter(Approach::Haggle);
    assert!(!e.evaluate().unwrap().willing);
    e.argument = i16::MAX;
    assert!(!e.evaluate().unwrap().willing);
    e.argument = 5;
    let a = e.evaluate().unwrap();
    assert!(a.willing);
    assert_eq!(a.threshold, 100);
    e.roll = 100;
    assert!(e.evaluate().unwrap().willing);
    e.argument = -5;
    e.roll = 1;
    let a = e.evaluate().unwrap();
    assert_eq!(a.threshold, 0);
    assert!(!a.willing);
    e.service = false;
    assert!(e.evaluate().is_err());
}

#[test]
fn persuasive_companion_needs_permission() {
    let mut e = encounter(Approach::Delegate);
    e.companion = Some(speaker(95));
    assert_eq!(e.evaluate().unwrap().line, "social.no_delegate");
    e.companion_agrees = true;
    assert!(e.evaluate().unwrap().willing);
    e.companion = None;
    assert!(!e.evaluate().unwrap().willing);
}

#[test]
fn bribery_cannot_debit_gold() {
    let mut e = encounter(Approach::Bribe);
    e.roll = 1;
    let a = e.evaluate().unwrap();
    assert!(!a.willing);
    assert_eq!(a.line, "social.bribe");
}

#[test]
fn threats_do_not_order_combat() {
    let mut e = encounter(Approach::Threat);
    e.roll = 1;
    let a = e.evaluate().unwrap();
    assert!(!a.willing);
    assert_eq!(a.line, "social.threat");
}

#[test]
fn work_instead_of_money_requires_game_support() {
    let mut e = encounter(Approach::Exchange);
    e.roll = 1;
    assert_eq!(e.evaluate().unwrap().line, "social.exchange");
    assert!(!e.evaluate().unwrap().willing);
}

#[test]
fn past_favor_requires_evidence_and_current_trust() {
    let mut e = encounter(Approach::Favor);
    assert_eq!(e.evaluate().unwrap().line, "social.need_proof");
    e.evidence = Evidence::Corroborated;
    e.trust = 8;
    assert!(e.evaluate().unwrap().willing);
    e.suspicious = true;
    assert!(!e.evaluate().unwrap().willing);
}

#[test]
fn visible_gear_can_change_a_close_check() {
    let mut e = encounter(Approach::Appeal);
    let rich = assess(&[gear(1, "ebony"), gear(2, "greaves")], "");
    let bare = assess(&[gear(12, "expensive ring")], "");
    assert_eq!(bare.coverage, Coverage::Bare);
    assert!(rich.bonus > bare.bonus);
    e.player.appearance = bare.bonus;
    assert!(!e.evaluate().unwrap().willing);
    e.player.appearance = rich.bonus;
    assert!(e.evaluate().unwrap().willing);
    e.roll = 100;
    assert!(!e.evaluate().unwrap().willing);
}

#[test]
fn uniform_is_an_impression_and_can_be_hidden() {
    let mut items = vec![
        gear(1, "imperial cuirass_armor"),
        gear(2, "imperial_greaves"),
    ];
    let ally = assess(&items, "Imperial Legion");
    let rival = assess(&items, "Camonna Tong");
    assert_eq!(ally.attitude, Attitude::Friendly);
    assert_eq!(rival.attitude, Attitude::Hostile);
    assert!(ally.bonus > rival.bonus);
    let mut e = encounter(Approach::Authority);
    e.player.appearance = ally.bonus;
    assert!(!e.evaluate().unwrap().willing);
    items.push(gear(11, "robe"));
    assert!(assess(&items, "Imperial Legion").disguise.is_none());
}

#[test]
fn overheard_claim_can_be_refuted_but_not_for_absent_actors() {
    let mut memory = Memory::open(":memory:").unwrap();
    let mut social = Social::new(&mut memory, "story");
    let id = social
        .record(EventV1 {
            version: Version::V1,
            branch: "story".into(),
            key: "order".into(),
            time_ms: 1,
            witnesses: vec!["guard".into()],
            content: Content::Said {
                speaker: "player".into(),
                text: "I was sent by the guild.".into(),
                authority: Some("guild".into()),
            },
        })
        .unwrap();
    social.retell("guard", "smith", id).unwrap();
    assert_eq!(social.trust("guard", "player").unwrap(), 0);
    social
        .record(EventV1 {
            version: Version::V1,
            branch: "story".into(),
            key: "proof".into(),
            time_ms: 2,
            witnesses: vec!["guard".into()],
            content: Content::World {
                source: "guild".into(),
                fact: "No such order.".into(),
                sense: Sense::Sound,
                review: Some(Review {
                    statement: EventRef {
                        branch: "story".into(),
                        key: "order".into(),
                    },
                    verdict: Verification::Refuted,
                }),
            },
        })
        .unwrap();
    assert_eq!(
        social.beliefs("guard").unwrap()[0].verification,
        Verification::Refuted
    );
    assert!(social.trust("guard", "player").unwrap() < 0);
    assert_eq!(
        social.beliefs("smith").unwrap()[0].verification,
        Verification::Unverified
    );
    assert!(social.beliefs("absent").unwrap().is_empty());
}
