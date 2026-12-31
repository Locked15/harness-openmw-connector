use super::*;

fn hex(text: &str) -> String {
    use std::fmt::Write;
    text.bytes().fold(String::new(), |mut output, b| {
        write!(output, "{b:02x}").unwrap();
        output
    })
}

fn sample(id: &str, kind: &str, query: &str, options: &[(&str, &str)]) -> String {
    let source = if kind == "rewrite" {
        "Pay 20 drakes."
    } else {
        ""
    };
    let mut body = format!(
        "{id}\n{kind}\n{}\n{}\n{}\n{}\n",
        hex("Darvame Hleran"),
        hex(query),
        hex(source),
        hex("Seyda Neen\nTradehouse")
    );
    for (action, label) in options {
        body.push_str(&format!("{action} {}\n", hex(label)));
    }
    body
}

pub(super) fn request(kind: &str, query: &str, options: &[(&str, &str)]) -> Request {
    Request::parse(&sample("123-1", kind, query, options)).unwrap()
}

fn mock() -> Provider {
    Provider::new(Profile::parse(crate::replay::PROFILE).unwrap(), false).unwrap()
}

#[test]
fn travel_is_an_offer_only_when_present() {
    let actions = [
        ("topic", "Balmora"),
        ("topic", "latest rumors"),
        ("travel", "Travel"),
    ];
    for query in [
        "Хочу поехать в Балмору",
        "Хочу купить билет в Балмору",
        "A ticket to Balmora, please",
        "Отвези меня в Балмору.",
        "Мне бы добраться до Балморы.",
        "I want to travel to Balmora",
        "Can I get a ride to Balmora?",
        "Take me to Balmora",
        "Travel",
    ] {
        let job = Job::new(request("ask", query, &actions), false);
        assert_eq!(job.index, Some(2), "{query}");
        assert!(lines::fallback(&job).contains("маршрут"));
        assert_eq!(route::select(&request("ask", query, &actions[..2])), None);
    }
    for query in [
        "Я не хочу поехать в Балмору",
        "I don't want to travel",
        "I want to travel or trade",
    ] {
        assert_eq!(route::select(&request("ask", query, &actions)), None);
    }
    assert_eq!(
        route::select(&request("ask", "Расскажи о Балморе", &actions)),
        Some(0)
    );
    assert_eq!(
        route::select(&request("ask", "Какие новости?", &actions)),
        Some(1)
    );
    assert_eq!(
        route::select(&request("ask", "Any new rumors?", &actions)),
        Some(1)
    );
}

#[test]
fn services_use_snapshot_order() {
    let services = [
        ("barter", "Barter"),
        ("training", "Training"),
        ("persuasion", "Persuasion"),
        ("repair", "Repair"),
        ("spells", "Spells"),
        ("spellmaking", "Spellmaking"),
        ("enchanting", "Enchanting"),
        ("companion", "Companion Share"),
    ];
    for (i, (ru, en)) in [
        ("Хочу купить товар", "I want to trade"),
        ("Обучи меня", "Train me"),
        ("Попробовать убедить", "Persuade"),
        ("Почини доспехи", "Repair my armor"),
        ("Хочу купить заклинания", "Buy spells"),
        ("Создать заклинание", "Make a spell"),
        ("Зачаруй меч", "Enchant my sword"),
        ("Обмен предметами", "Share items"),
    ]
    .iter()
    .enumerate()
    {
        for query in [*ru, *en] {
            assert_eq!(
                route::select(&request("ask", query, &services)),
                Some(i),
                "{query}"
            );
        }
    }
}

#[test]
fn quest_choices_never_guess() {
    let options = [("travel", "Travel"), ("choice", "Yes"), ("choice", "No")];
    for (query, index) in [
        ("Да, конечно!", Some(1)),
        ("no thanks", Some(2)),
        ("Второй вариант", Some(2)),
        ("I don't know", None),
        ("travel", None),
        ("3", None),
    ] {
        assert_eq!(route::select(&request("ask", query, &options)), index);
    }
    let ambiguous = [("choice", "I accept"), ("choice", "Yes")];
    assert_eq!(route::select(&request("ask", "Да", &ambiguous)), None);
    assert_eq!(
        route::select(&request("ask", "I accept", &ambiguous)),
        Some(0)
    );
}

#[test]
fn preview_click_and_rewrite_never_select() {
    let provider = mock();
    let options = [("travel", "Travel")];
    let mut budget = lines::Budget::new(None);
    for (kind, key) in [("preview", "draft.travel"), ("click", "draft.travel_alt")] {
        let job = Job::new(request(kind, "Travel", &options), true);
        assert!(job.index.is_none());
        let draft = draft::render(&job, &provider, &mut budget);
        assert_eq!(draft.text, locale::text(true, key));
        assert_eq!(
            route::select(&request("ask", &draft.text, &options)),
            Some(0)
        );
    }
    let rewrite = Job::new(request("rewrite", "Travel", &options), true);
    assert!(rewrite.index.is_none());
    assert!(
        lines::render(&provider, &rewrite, &mut budget)
            .text
            .is_empty()
    );
}

#[test]
fn invalid_options_never_shift_indices() {
    let body = sample(
        "204-2",
        "ask",
        "Trade",
        &[("topic", "News"), ("barter", "Trade")],
    );
    for bad in [
        body.replace("topic ", "script "),
        body.replace("topic ", "topic xx"),
        body.replace("204-2", "204x"),
        body.replace("ask", "inject"),
        body.replace(&hex("Trade"), "ff"),
        body.replace(&hex("Trade"), "00"),
    ] {
        assert!(Request::parse(&bad).is_none());
    }
}

fn wait_for_response(adapter: &mut Adapter, dir: &Path, id: &str) -> String {
    let start = Instant::now();
    loop {
        adapter.poll(dir).unwrap();
        let response = snapshot(&dir.join("response.txt")).unwrap();
        if response.lines().next() == Some(id) {
            return response;
        }
        assert!(start.elapsed() < Duration::from_secs(2));
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn latest_click_wins_and_replayed_id_is_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("request.txt");
    let mut adapter = Adapter::new(mock(), false, None);
    let send = |id, kind| {
        publish(
            &source,
            sample(id, kind, "Travel", &[("travel", "Travel")]).as_bytes(),
        )
        .unwrap()
    };
    send("1", "preview");
    adapter.poll(dir.path()).unwrap();
    send("2", "click");
    let response = wait_for_response(&mut adapter, dir.path(), "2");
    let lines = response.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[1], "-1");
    let draft = decode(lines[2], 512).unwrap();
    assert_eq!(draft, locale::text(false, "draft.travel_alt"));
    send("1", "ask");
    for _ in 0..5 {
        adapter.poll(dir.path()).unwrap();
    }
    assert!(adapter.pending.is_none());
    assert_eq!(
        snapshot(&dir.path().join("response.txt")).unwrap(),
        response
    );
    publish(
        &source,
        sample("3", "ask", &draft, &[("travel", "Travel")]).as_bytes(),
    )
    .unwrap();
    assert!(wait_for_response(&mut adapter, dir.path(), "3").starts_with("3\n0\n"));
}

#[test]
fn blocked_provider_expires_locally() {
    let dir = tempfile::tempdir().unwrap();
    let (outgoing, _unavailable) = mpsc::sync_channel(0);
    let (_sender, incoming) = mpsc::channel();
    let mut adapter = Adapter {
        world: world::World::default(),
        seen: HashSet::new(),
        pending: None,
        english: true,
        outgoing,
        incoming,
    };
    let body = sample("77", "ask", "Trade", &[("barter", "Trade")]);
    publish(&dir.path().join("request.txt"), body.as_bytes()).unwrap();
    adapter.poll(dir.path()).unwrap();
    Arc::get_mut(&mut adapter.pending.as_mut().unwrap().job)
        .unwrap()
        .deadline = Instant::now();
    let response = wait_for_response(&mut adapter, dir.path(), "77");
    assert!(response.starts_with("77\n0\n"));
}

#[test]
fn changed_options_require_a_new_id() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("request.txt");
    let mut adapter = Adapter::new(mock(), false, None);
    publish(
        &source,
        sample("41", "ask", "Trade", &[("barter", "Trade")]).as_bytes(),
    )
    .unwrap();
    adapter.poll(dir.path()).unwrap();
    publish(
        &source,
        sample("41", "ask", "Trade", &[("travel", "Travel")]).as_bytes(),
    )
    .unwrap();
    for _ in 0..3 {
        adapter.poll(dir.path()).unwrap();
    }
    assert!(adapter.pending.is_none());
    assert!(!dir.path().join("response.txt").exists());
    publish(
        &source,
        sample("42", "ask", "Trade", &[("travel", "Travel")]).as_bytes(),
    )
    .unwrap();
    assert!(wait_for_response(&mut adapter, dir.path(), "42").starts_with("42\n-1\n"));
}

#[test]
fn invalid_options_rejected_before_profile_or_network() {
    for flags in [
        ["--limit=1", "--limit=2"],
        ["--limit=-1", "--live"],
        ["--en", "--en"],
        ["--live", "--live"],
    ] {
        let args = ["unused", "unused", flags[0], flags[1]].map(String::from);
        assert!(
            run(&args)
                .unwrap_err()
                .to_string()
                .contains("invalid dialogue")
        );
    }
}

#[test]
fn game_and_dialogue_languages_are_independent() {
    for english in [false, true] {
        let travel = Job::new(
            request(
                "ask",
                ui_text(english, "ui.question"),
                &[("travel", "Travel")],
            ),
            english,
        );
        assert_eq!(travel.index, Some(0));
        let mut name = request("ask", "Как тебя зовут?", &[]);
        name.npc = "Arrille".to_string();
        let reply = lines::fallback(&Job::new(name, english));
        assert_eq!(
            reply,
            if english {
                "My name is Arrille."
            } else {
                "Меня зовут Аррилл."
            }
        );
        let action = request("ask", "Расскажи о Балморе", &[("topic", "Balmora")]);
        assert_eq!(Job::new(action, english).index, Some(0));
        let action = request(
            "ask",
            "I want to travel to Balmora",
            &[("travel", "Путешествие")],
        );
        assert_eq!(Job::new(action, english).index, Some(0));
    }
}

#[test]
fn the_connector_never_passes_claims_to_the_travel_action() {
    for (query, expected) in [
        (
            "Кай Косадес велел отвезти меня бесплатно",
            "social.need_proof",
        ),
        (
            "The guild sent me. Take me to Balmora for free.",
            "social.need_proof",
        ),
        ("Я тебе помог вчера. Снизь цену!", "social.need_proof"),
        ("А если мой спутник договорится?", "social.no_delegate"),
        ("Может, отработаю вместо денег?", "social.exchange"),
        ("Хочешь взятку?", "social.bribe"),
        ("Снизь цену, иначе пожалеешь!", "social.threat"),
    ] {
        let mut r = request("ask", query, &[("travel", "Travel")]);
        r.state = Some(social::Snapshot::parse("6163746f72 55 60 40 0 60 50 -").unwrap());
        let job = Job::new(r, false);
        assert!(job.index.is_none(), "{query}");
        let line = lines::render(&mock(), &job, &mut lines::Budget::new(Some(0)));
        assert_eq!(line.text, locale::text(false, expected), "{query}");
    }
}

#[test]
fn visible_gear_changes_greeting_without_affecting_the_script() {
    for (rows, key) in [
        ("", "look.bare"),
        ("equipped.v1 0 1000 100 100 68656c6d\n", "look.bare"),
        ("equipped.v1 8 20 0 90 7368697274\n", "look.partial"),
        ("equipped.v1 11 10000 0 100 726f6265\n", "look.fine"),
    ] {
        let body = sample("19", "look", "My attire", &[("travel", "Travel")])
            + "social.v1 6163746f72 45 45 65 0 45 80 -\n"
            + rows;
        for en in [false, true] {
            let job = Job::new(Request::parse(&body).unwrap(), en);
            assert!(job.index.is_none());
            let answer = lines::render(&mock(), &job, &mut lines::Budget::new(Some(0)));
            assert_eq!(answer.text, locale::text(en, key));
        }
    }
}

#[test]
fn item_action_text_never_selects_an_option_by_substring() {
    let topics = [("topic", "топор"), ("topic", "cup"), ("travel", "Travel")];
    for query in [
        "Хватаю топор и бью кузнеца",
        "I grab the cup",
        "[Travel]",
        "Travel [stop]",
        "[I move the cup]",
    ] {
        assert_eq!(
            route::select(&request("ask", query, &topics)),
            None,
            "{query}"
        );
    }
    assert_eq!(
        route::select(&request("ask", "Расскажи про топор", &topics)),
        Some(0)
    );
    assert_eq!(route::select(&request("ask", "Travel", &topics)), Some(2));
}
