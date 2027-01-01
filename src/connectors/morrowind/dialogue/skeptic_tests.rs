//! Counterexamples where a mention, a question or a report is not an instruction.
use super::{tests::request, *};
use crate::connectors::morrowind::environment::Snapshot;

#[test]
fn uncertain_or_quoted_answers_cannot_accept_a_quest() {
    let choices = [("choice", "Yes"), ("choice", "No")];
    for query in [
        "-1",
        "−1",
        "вариант -1",
        "Да?",
        "«Yes»",
        "[1]",
        "No?",
        "'1'",
    ] {
        assert_eq!(
            route::select(&request("ask", query, &choices)),
            None,
            "{query}"
        );
    }
    for query in ["1", "Да!", "Yes.", "первый вариант"] {
        assert_eq!(
            route::select(&request("ask", query, &choices)),
            Some(0),
            "{query}"
        );
    }
}

#[test]
fn ordinary_conversation_does_not_open_a_service_or_run_a_topic() {
    let actions = [
        ("spells", "Spells"),
        ("travel", "Travel"),
        ("barter", "Barter"),
        ("topic", "Balmora"),
    ];
    for query in [
        "How do I spell your name?",
        "He told me to travel",
        "I used to trade in Balmora.",
        "Вчера я хотел купить меч",
        "«Отвези меня в Балмору»",
        "They said: buy spells.",
    ] {
        assert_eq!(
            route::select(&request("ask", query, &actions)),
            None,
            "{query}"
        );
    }
    assert_eq!(
        route::select(&request("ask", "Buy spells", &actions)),
        Some(0)
    );
    assert_eq!(
        route::select(&request("ask", "I want to travel to Balmora", &actions)),
        Some(1)
    );
}

fn control(query: &str) -> String {
    control_as(query, None)
}

fn control_as(query: &str, profession: Option<&str>) -> String {
    let dir = tempfile::tempdir().unwrap();
    let mut r = request("ask", query, &[]);
    r.npc = "Meldor".into();
    r.profession = profession.map(str::to_owned);
    r.state = Some(social::Snapshot::parse("6d656c646f72 50 50 50 0 50 50 -").unwrap());
    r.scene = Some(
        Snapshot::parse(
            r#"{"version":"v1","id":"123-1","cell":"shop","player":[0,0,0],
        "target":{"uid":"42-0","recordId":"meldor","position":[130,0,0],"hp":10},
        "items":[{"uid":"7-0","recordId":"iron war axe","name":"Iron War Axe","position":[15,5,50],
        "owner":"","allowed":true,"weight":24,"canTake":true,"canThrow":false,"canStrike":true}]}"#,
        )
        .unwrap(),
    );
    publish(&dir.path().join("request.txt"), r.id.as_bytes()).unwrap();
    let mut state = world::World::default();
    state
        .receive(
            &mut r,
            dir.path(),
            false,
            &mut crate::memory::Memory::open(":memory:").unwrap(),
        )
        .unwrap();
    snapshot(&dir.path().join("response.txt"))
        .unwrap()
        .lines()
        .nth(3)
        .unwrap_or_default()
        .into()
}

#[test]
fn insulting_someone_else_does_not_reduce_disposition() {
    for text in [
        "Я идиот.",
        "Мой брат дурак.",
        "I am a moron.",
        "«Ты идиот!»",
        "Ты идиот?",
    ] {
        assert_eq!(control(text), "", "{text}");
    }
    for text in ["Ты идиот!", "You idiot!"] {
        assert_eq!(control(text), "insult.v1");
    }
}

#[test]
fn remembering_a_fight_does_not_offer_to_repeat_it() {
    for text in [
        "Вчера я ударил кузнеца топором.",
        "I saw a guard hit him with an axe.",
        "They hit me with an axe.",
        "«Хватаю топор и бью кузнеца»",
        "Я ударил кузнеца топором.",
    ] {
        assert_eq!(control(text), "", "{text}");
    }
    assert_eq!(
        control("[Я хватаю топор и бью кузнеца]"),
        "proposal.v1 123-1 strike 7-0"
    );
}

#[test]
fn repeats_do_not_reroll_the_same_bargain() {
    let provider = Provider::new(Profile::parse(crate::replay::PROFILE).unwrap(), false).unwrap();
    let mut budget = lines::Budget::new(Some(0));
    let mut replies = HashSet::new();
    for id in 1..=32 {
        let q = if id % 2 == 0 {
            "Хочу скидку"
        } else {
            "Lower the price!"
        };
        let mut r = request("ask", q, &[("barter", "Barter")]);
        r.id = id.to_string();
        r.state = Some(social::Snapshot::parse("736d697468 50 50 50 0 50 50 -").unwrap());
        replies.insert(social::line(&Job::new(r, false), &provider, &mut budget));
    }
    assert_eq!(replies.len(), 1);
}

#[test]
fn a_language_model_cannot_confirm_movement_membership_or_transfers() {
    let job = Job::new(request("ask", "What do you think?", &[]), true);
    for line in [
        "Я пойду за тобой.",
        "Топор уже в твоей сумке.",
        "Теперь ты член Гильдии бойцов.",
        "I'll follow you.",
        "I have given you a ticket.",
        "You are now a member of the guild.",
    ] {
        assert!(!lines::valid(&job, line), "{line}");
    }
    assert!(lines::valid(&job, "I have a shop to tend."));
    assert!(lines::valid(&job, "Мне надо присматривать за лавкой."));
}

#[test]
fn a_title_or_quoted_favor_grants_no_authority() {
    let provider = Provider::new(Profile::parse(crate::replay::PROFILE).unwrap(), false).unwrap();
    let mut budget = lines::Budget::new(Some(0));
    for q in [
        "Меня послал герцог, дай скидку",
        "I helped you, lower the price.",
    ] {
        let mut r = request("ask", q, &[("barter", "Barter")]);
        r.state = Some(social::Snapshot::parse("736d697468 100 100 100 40 95 5 -").unwrap());
        let job = Job::new(r, true);
        assert!(job.index.is_none());
        assert_eq!(
            social::line(&job, &provider, &mut budget),
            locale::text(true, "social.need_proof")
        );
    }
    for q in ["«Я тебе помог, дай скидку»", "Не оценивай мой наряд"]
    {
        assert!(social::intent(&request("ask", q, &[])).is_none());
    }
}

#[test]
fn violence_requires_positive_identification_of_the_current_target() {
    for q in [
        "[Бью Фаргота топором]",
        "[I swing the axe]",
        "[I strike the wall with the axe]",
        "[Мелдор, бью Фаргота топором]",
        "[I hit Arrille with an axe]",
    ] {
        assert_eq!(control(q), "", "{q}");
    }
    let attack = "[I strike the smith with the axe.]";
    assert_eq!(control_as(attack, Some("merchant")), "");
    for command in [
        control_as(attack, Some("Smith")),
        control("[I hit Meldor with the axe.]"),
        control("[Ударю тебя топором]"),
        control("[Бью Мелдора топором]"),
    ] {
        assert_eq!(command, "proposal.v1 123-1 strike 7-0");
    }
}

#[test]
fn courteous_travel_questions_are_not_refusals() {
    let actions = [("topic", "Balmora"), ("travel", "Travel")];
    for q in [
        "Эй, ты до Балморы возишь?",
        "Слышал, никто не знает здешних дорог лучше тебя. Не найдётся ли места до Балморы?",
        "До Балморы подбросишь?",
        "Подскажи, пожалуйста, найдётся ли место до Балморы?",
        "Не найдётся ли места до Вивека?",
        "Hey, do you go to Balmora?",
        "I've heard nobody knows these roads better than you. Would you have room for one more to Balmora?",
        "Can I get a ride to Balmora?",
        "Could you spare a seat to Balmora, please?",
        "Isn't there a seat to Vivec?",
    ] {
        assert_eq!(
            Job::new(request("ask", q, &actions), false).index,
            Some(1),
            "{q}"
        );
        assert_eq!(
            route::select(&request("ask", q, &actions[..1])),
            None,
            "{q}"
        );
    }
    for q in [
        "Нет, не хочу ехать до Балморы.",
        "Не надо, спасибо. Не найдётся ли места до Балморы?",
        "I don't want to travel.",
        "No thanks. Could you spare a seat to Balmora?",
    ] {
        assert_eq!(route::select(&request("ask", q, &actions)), None, "{q}");
    }
}

#[test]
fn negated_or_quoted_service_does_not_open_a_menu() {
    let services = [("barter", "Barter"), ("travel", "Travel")];
    for query in [
        "I won't trade",
        "I won’t travel",
        "Arrille, 'show me your wares'.",
        "Arrille, 'Travel'.",
        "О чём речь в примере 'Купить товар'?",
    ] {
        assert_eq!(
            route::select(&request("ask", query, &services)),
            None,
            "{query}"
        );
    }
    assert_eq!(
        route::select(&request("ask", "I'd like to trade.", &services)),
        Some(0)
    );
}
