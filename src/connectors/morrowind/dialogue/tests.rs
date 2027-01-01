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

fn wait_for_response(adapter: &mut Adapter, memory: &mut Memory, dir: &Path, id: &str) -> String {
    let start = Instant::now();
    loop {
        adapter.poll(dir, memory).unwrap();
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
    let mut memory = Memory::open(":memory:").unwrap();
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
    adapter.poll(dir.path(), &mut memory).unwrap();
    send("2", "click");
    let response = wait_for_response(&mut adapter, &mut memory, dir.path(), "2");
    let lines = response.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[1], "-1");
    let draft = decode(lines[2], 512).unwrap();
    assert_eq!(draft, locale::text(false, "draft.travel_alt"));
    send("1", "ask");
    for _ in 0..5 {
        adapter.poll(dir.path(), &mut memory).unwrap();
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
    assert!(wait_for_response(&mut adapter, &mut memory, dir.path(), "3").starts_with("3\n0\n"));
}

#[test]
fn blocked_provider_expires_locally() {
    let mut memory = Memory::open(":memory:").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let (outgoing, _unavailable) = mpsc::sync_channel(0);
    let (_sender, incoming) = mpsc::channel();
    let mut adapter = Adapter {
        live: false,
        library: false,
        _worker: Worker(None),
        world: world::World::default(),
        seen: HashSet::new(),
        pending: None,
        native_history: Default::default(),
        awaiting_receipt: VecDeque::new(),
        english: true,
        outgoing,
        incoming,
    };
    let body = sample("77", "ask", "Trade", &[("barter", "Trade")]);
    publish(&dir.path().join("request.txt"), body.as_bytes()).unwrap();
    adapter.poll(dir.path(), &mut memory).unwrap();
    Arc::get_mut(&mut adapter.pending.as_mut().unwrap().job)
        .unwrap()
        .deadline = Instant::now();
    let response = wait_for_response(&mut adapter, &mut memory, dir.path(), "77");
    assert!(response.starts_with("77\n0\n"));
}

#[test]
fn changed_options_require_a_new_id() {
    let mut memory = Memory::open(":memory:").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("request.txt");
    let mut adapter = Adapter::new(mock(), false, None);
    publish(
        &source,
        sample("41", "ask", "Trade", &[("barter", "Trade")]).as_bytes(),
    )
    .unwrap();
    adapter.poll(dir.path(), &mut memory).unwrap();
    publish(
        &source,
        sample("41", "ask", "Trade", &[("travel", "Travel")]).as_bytes(),
    )
    .unwrap();
    for _ in 0..3 {
        adapter.poll(dir.path(), &mut memory).unwrap();
    }
    assert!(adapter.pending.is_none());
    assert!(!dir.path().join("response.txt").exists());
    publish(
        &source,
        sample("42", "ask", "Trade", &[("travel", "Travel")]).as_bytes(),
    )
    .unwrap();
    assert!(wait_for_response(&mut adapter, &mut memory, dir.path(), "42").starts_with("42\n-1\n"));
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

fn identified(id: &str, kind: &str, query: &str, instance: &str) -> String {
    format!(
        "{}social.v1 {} 70 50 50 0 50 50 -\ninstance.v1 {}\n",
        sample(id, kind, query, &[]),
        hex("darvame hleran"),
        hex(instance)
    )
}

#[test]
fn voiced_and_displayed_turns_share_only_the_confirmed_instance_and_slot() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let mut memory = Memory::open(":memory:")?;
    let mut adapter = Adapter::new(mock(), false, None);
    let actor = crate::connectors::morrowind::memory_key("darvame hleran", Some("0x10"));
    let other = crate::connectors::morrowind::memory_key("darvame hleran", Some("0x11"));
    memory.remember_turn(&actor, "I arrived on a ship.", "Welcome.")?;
    memory.remember_turn(&other, "private", "unrelated")?;
    memory.save("before")?;
    let query = "My boat is called Moonlight.";
    publish(
        &path.join("request.txt"),
        identified("12-7", "ask", query, "0x10").as_bytes(),
    )?;
    adapter.poll(path, &mut memory)?;
    let history = &adapter.pending.as_ref().unwrap().job.history;
    assert_eq!(
        history,
        &[("I arrived on a ship.".to_string(), "Welcome.".to_string())]
    );
    let response = wait_for_response(&mut adapter, &mut memory, path, "12-7");
    let reply = decode(response.lines().nth(2).unwrap(), 2048).unwrap();
    assert!(!reply.is_empty());
    adapter.receipt("12-6", &mut memory)?;
    assert_eq!(memory.recent_turns(&actor)?.len(), 1);
    adapter.receipt("12-7", &mut memory)?;
    adapter.receipt("12-7", &mut memory)?;
    assert_eq!(memory.recent_turns(&actor)?.len(), 2);
    assert_eq!(memory.last_turn(&actor)?, Some((query.to_owned(), reply)));
    memory.save("after")?;
    memory.load_checkpoint(Some("before"))?;
    adapter.reset(path, "h1-before")?;
    adapter.poll(path, &mut memory)?;
    assert!(adapter.pending.is_none());
    assert_eq!(memory.recent_turns(&actor)?.len(), 1);
    publish(
        &path.join("request.txt"),
        identified("12-8", "ask", "Unseen", "0x11").as_bytes(),
    )?;
    adapter.poll(path, &mut memory)?;
    assert_eq!(
        adapter.pending.as_ref().unwrap().job.history,
        vec![("private".to_owned(), "unrelated".to_owned())]
    );
    wait_for_response(&mut adapter, &mut memory, path, "12-8");
    memory.load_checkpoint(Some("after"))?;
    adapter.receipt("12-8", &mut memory)?;
    assert_eq!(memory.recent_turns(&other)?.len(), 1);
    assert_eq!(memory.recent_turns(&actor)?.len(), 2);
    memory.load_checkpoint(None)?;
    adapter.reset(path, "h1-empty")?;
    assert!(memory.last_turn(&actor)?.is_none());
    Ok(())
}

#[test]
fn drafts_rewrites_and_unbound_requests_do_not_create_shared_turns() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let mut adapter = Adapter::new(mock(), false, None);
    let mut memory = Memory::open(":memory:")?;
    let key = crate::connectors::morrowind::memory_key("darvame hleran", Some("0x1"));
    memory.remember_turn(&key, "private", "history")?;
    for (n, kind) in ["preview", "click", "rewrite", "ask"].iter().enumerate() {
        let id = format!("13-{n}");
        let mut req = identified(&id, kind, "Hello", "0x1");
        if *kind == "ask" {
            req.truncate(req.find("instance.v1").unwrap());
        }
        publish(&path.join("request.txt"), req.as_bytes())?;
        adapter.poll(path, &mut memory)?;
        assert_eq!(
            adapter.pending.as_ref().unwrap().job.history.len(),
            usize::from(*kind == "rewrite")
        );
        wait_for_response(&mut adapter, &mut memory, path, &id);
        adapter.receipt(&id, &mut memory)?;
        assert!(adapter.awaiting_receipt.is_empty());
    }
    assert_eq!(memory.recent_turns(&key)?.len(), 1);
    assert!(memory.recent_turns("darvame hleran")?.is_empty());
    let body = identified("14-1", "ask", "Hello", "0x11");
    for invalid in [
        identified("14-2", "ask", "Hello", ""),
        identified("14-3", "ask", "Hello", "\n"),
        format!("{body}instance.v1 61\n"),
    ] {
        assert!(Request::parse(&invalid).is_none());
    }
    Ok(())
}

#[test]
fn a_delayed_receipt_survives_the_next_publication_but_not_a_load() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let mut memory = Memory::open(":memory:")?;
    let mut adapter = Adapter::new(mock(), false, None);
    for id in ["91-1", "91-2", "91-3"] {
        publish(
            &path.join("request.txt"),
            identified(id, "ask", "Hello", "0x20").as_bytes(),
        )?;
        wait_for_response(&mut adapter, &mut memory, path, id);
    }
    let actor = crate::connectors::morrowind::memory_key("darvame hleran", Some("0x20"));
    for id in ["91-1", "91-1", "91-2"] {
        adapter.receipt(id, &mut memory)?;
    }
    assert_eq!(memory.recent_turns(&actor)?.len(), 2);
    adapter.reset(path, "h1-99")?;
    adapter.receipt("91-3", &mut memory)?;
    assert_eq!(memory.recent_turns(&actor)?.len(), 2);
    Ok(())
}

#[test]
fn standalone_uses_display_marker_and_forgets_on_engine_clear() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path();
    let mut connection = Connection {
        dir: path.into(),
        adapter: Adapter::new(mock(), false, None),
        _lock: fs::File::create(path.join("lock"))?,
    };
    let mut stamp = String::new();
    let mut memory = Memory::open(":memory:")?;
    publish(
        &path.join("request.txt"),
        identified("52-4", "ask", "Hello", "0x50").as_bytes(),
    )?;
    wait_for_response(&mut connection.adapter, &mut memory, path, "52-4");
    let actor = crate::connectors::morrowind::memory_key("darvame hleran", Some("0x50"));
    assert!(memory.last_turn(&actor)?.is_none());
    publish(&path.join("displayed.txt"), b"52-4\n")?;
    connection.standalone(&mut memory, &mut stamp)?;
    assert_eq!(memory.recent_turns(&actor)?.len(), 1);
    publish(&path.join("reset.txt"), b"15\n")?;
    connection.standalone(&mut memory, &mut stamp)?;
    assert!(memory.last_turn(&actor)?.is_none());
    assert!(connection.adapter.pending.is_none());
    Ok(())
}

#[test]
fn locked_publication_reuses_result_and_never_resurrects_a_retired_id() {
    let dir = tempfile::tempdir().unwrap();
    let mut memory = Memory::open(":memory:").unwrap();
    let mut adapter = Adapter::new(mock(), true, None);
    adapter.library = true;
    let input = dir.path().join("request.txt");
    let output = dir.path().join("response.txt");
    let write = |id, kind| {
        publish(
            &input,
            sample(id, kind, "Travel", &[("travel", "Travel")]).as_bytes(),
        )
        .unwrap()
    };
    for (id, kind) in [("51", "preview"), ("52", "click")] {
        write(id, kind);
        let start = Instant::now();
        let err = loop {
            if let Err(e) = adapter.poll_with(dir.path(), &mut memory, |_, _, _, _| {
                Err(io::ErrorKind::PermissionDenied.into())
            }) {
                break e;
            }
            assert!(start.elapsed() < Duration::from_secs(2));
            thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(backoff(err.as_ref(), 0), Some(INTERVAL));
        assert!(backoff(err.as_ref(), 12).is_none());
        let current = adapter.pending.as_mut().unwrap();
        current.answer.as_mut().unwrap().text = "cached".into();
        current.sent = false;
        if id == "51" {
            adapter.poll(dir.path(), &mut memory).unwrap();
            assert_eq!(
                snapshot(&output).unwrap(),
                format!("51\n-1\n{}\n", hex("cached"))
            );
        }
    }
    write("53", "ask");
    let response = wait_for_response(&mut adapter, &mut memory, dir.path(), "53");
    assert!(response.starts_with("53\n0\n"));
    write("52", "click");
    adapter.poll(dir.path(), &mut memory).unwrap();
    assert!(adapter.pending.is_none());
    assert_eq!(snapshot(&output).unwrap(), response);
    assert!(backoff(&io::Error::from(io::ErrorKind::InvalidData), 0).is_none());
}

#[test]
fn menu_language_governs_previews_and_accepts_explicit_foreign_speech() {
    let dir = tempfile::tempdir().unwrap();
    let mut memory = Memory::open(":memory:").unwrap();
    let mut adapter = Adapter::new(mock(), false, None);
    adapter.library = true;
    for (id, kind, language, query, english) in [
        ("71", "preview", "ru", "Travel", false),
        ("72", "click", "en", "Travel", true),
        ("73", "ask", "en", "Что такое Имперский легион?", false),
        ("74", "ask", "ru", "Where can I find Balmora?", true),
        ("75", "ask", "ru", "Imperial Legion", false),
        ("76", "ask", "en", "Привет", false),
    ] {
        let options = hex(&format!("offline||{language}|||||||||||0|0|1"));
        let mut body = sample(
            id,
            kind,
            query,
            &[("travel", "Travel"), ("topic", "Imperial Legion")],
        );
        body.push_str(&format!("options.v1 {options}\n"));
        publish(&dir.path().join("request.txt"), body.as_bytes()).unwrap();
        let reply = wait_for_response(&mut adapter, &mut memory, dir.path(), id);
        let text = decode(reply.lines().nth(2).unwrap(), 2048).unwrap();
        assert!(language::accepts(english, &text), "{id} {text}");
    }
}

#[test]
fn direct_insult_can_offer_persuasion_but_cannot_select_taunt() {
    let dir = tempfile::tempdir().unwrap();
    let mut memory = Memory::open(":memory:").unwrap();
    let mut adapter = Adapter::new(mock(), false, None);
    adapter.library = true;
    for (id, query, expected) in [
        ("81", "Ты дурак!", "0"),
        ("82", "Он сказал «Ты дурак!»", "-1"),
        ("83", "Ты дурак?", "-1"),
        ("84", "[Ты дурак!]", "-1"),
        ("85", "You fool!", "0"),
    ] {
        let body = sample(id, "ask", query, &[("persuasion", "Persuasion")]);
        publish(&dir.path().join("request.txt"), body.as_bytes()).unwrap();
        let reply = wait_for_response(&mut adapter, &mut memory, dir.path(), id);
        assert_eq!(reply.lines().nth(1), Some(expected));
    }
}

#[test]
fn isolated_transactions_are_monotonic_and_never_switch_sessions() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let profile = root.join("offline.toml");
    fs::write(&profile, crate::replay::PROFILE).unwrap();
    let mailbox = root.join("request.txt");
    let request = |id: &str| sample(id, "ask", "Travel", &[("travel", "Travel")]);
    fs::write(&mailbox, request("80")).unwrap();
    let mut conn =
        Connection::open(root, profile.to_str().unwrap(), false, true, None, None).unwrap();
    conn.adapter.library = true;
    let mut memory = Memory::open(":memory:").unwrap();
    let mut stamp = String::new();
    let mut transport = transactions::Transport::prepare(root).unwrap();
    assert_eq!(
        fs::read(root.join("features.v2")).unwrap(),
        b"transactions-v2\n"
    );
    let mut tick = || transport.poll(&mut conn, &mut memory, &mut stamp).unwrap();
    tick();
    let token = "a".repeat(32);
    let active = root.join("session.active");
    let base = root.join(format!("transactions-{token}"));
    let other = root.join(format!("transactions-{}", "b".repeat(32)));
    fs::write(&active, &token).unwrap();
    let put = |base: &Path, id: &str, body: &str| {
        let path = base.join(id);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("request.txt"), request(body)).unwrap();
        path.join("response.txt")
    };
    let foreign = put(&other, "500", "500");
    let latest = put(&base, "10", "10");
    let old = put(&base, "9", "9");
    put(&base, "099", "099");
    #[cfg(unix)]
    std::os::unix::fs::symlink(other.join("500"), base.join("600")).unwrap();
    let wait = |tick: &mut dyn FnMut(), path: &Path| {
        let start = Instant::now();
        while !path.exists() {
            tick();
            assert!(start.elapsed() < Duration::from_secs(2));
            thread::sleep(Duration::from_millis(1));
        }
    };
    wait(&mut tick, &latest);
    assert!(snapshot(&latest).unwrap().starts_with("10\n0\n"));
    fs::remove_dir_all(base.join("10")).unwrap();
    fs::write(&mailbox, request("81")).unwrap();
    tick();
    let replay = put(&base, "10", "10");
    tick();
    let occupied = put(&base, "11", "11");
    fs::write(&occupied, "prior").unwrap();
    tick();
    assert_eq!(snapshot(&occupied).unwrap(), "prior");
    let mismatch = put(&base, "12", "13");
    tick();
    put(&base, "13", "13");
    tick();
    fs::remove_dir_all(base.join("13")).unwrap();
    tick();
    let next = put(&base, "14", "14");
    wait(&mut tick, &next);
    fs::write(&active, "b".repeat(32)).unwrap();
    for _ in 0..10 {
        tick();
    }
    for path in [old, foreign, replay, mismatch, root.join("response.txt")] {
        assert!(!path.exists())
    }
    fs::write(root.join("features.v2"), "invalid").unwrap();
    assert!(transactions::Transport::prepare(root).is_err());
}

#[test]
fn same_speaker_and_action_keep_the_roll_across_languages_and_grades() {
    let settings =
        Settings::parse("auto||en|||||||||||0|0|1|50,50,0,50|0|666172676f7468,45,50,0,0,0,1,50")
            .unwrap();
    let options = [("persuasion", "Persuasion")];
    let evaluate = |query: &str, grade| {
        let mut job = Job::new(request("ask", query, &options), true);
        job.check = approach::classify(&job.request, true, Some(&settings));
        job.options = Some(settings.clone());
        approach::result(&job, grade).map(|(_, event)| event)
    };
    for (verb, en, ru) in [
        (
            "taunt",
            "You could lose your ring in an empty pocket!",
            "Ты болван!",
        ),
        (
            "admire",
            "I admire your courage, Fargoth.",
            "Восхищаюсь твоим мужеством.",
        ),
        ("theft", "[I steal the bread.]", "[Краду хлеб.]"),
        (
            "follow",
            "They are robbing you again. I can help, come with me!",
            "Тебя опять обкрадывают. Я хочу помочь, пойдём со мной!",
        ),
    ] {
        let low = evaluate(en, -5).unwrap();
        let high = evaluate(ru, 5).unwrap();
        assert!(
            low.starts_with(&format!("result.v1 {verb} -5 0 ")),
            "{en}: {low}"
        );
        assert!(
            high.starts_with(&format!("result.v1 {verb} 5 100 ")),
            "{ru}: {high}"
        );
        assert_eq!(
            low.split_whitespace().nth(4),
            high.split_whitespace().nth(4)
        );
    }
    for phrase in [
        "Follow me.",
        "I helped you, please come with me.",
        "You fool?",
        "«Ты болван!»",
        "I steal the bread.",
        "[I steal a key.]",
        "They said you fool.",
        "I admire your courage, you fool!",
    ] {
        assert!(
            evaluate(phrase, 5).unwrap_or_default().is_empty(),
            "{phrase}"
        );
    }
    for kind in ["preview", "click"] {
        assert!(
            approach::classify(&request(kind, "You fool!", &options), true, Some(&settings))
                .is_none()
        );
    }
}

#[test]
fn bracketed_world_actions_require_explicit_intent_and_bound_targets() {
    use approach::Check;
    let mut s = Settings::parse(
        "auto||en|||||||||||0|0|1|50,50,0,50|0|6d656c646f72,45,50,0,1,0,0,50,65,50,1",
    )
    .unwrap();
    s.axes = Some(1);
    let intent = |query: &str| approach::classify(&request("ask", query, &[]), true, Some(&s));
    for q in [
        "[I grab the axe and strike the smith.]",
        "[Я хватаю топор, который валяется рядом и со всего размаху бью им по кузнецу]",
        "[I take the axe and hit you.]",
    ] {
        assert_eq!(intent(q), Some(Check::Strike), "{q}");
    }
    for q in [
        "[I steal the bread.]",
        "[Я краду хлеб]",
        "[I steal the bread as he turns away.]",
    ] {
        assert_eq!(intent(q), Some(Check::Theft("ingred_bread_01")), "{q}");
    }
    for q in [
        "I steal the bread.",
        "[I talk about stealing bread]",
        "[Stop stealing bread]",
        "[I grab the axe and strike the smith or the guard]",
        "[I imagine I grab the axe and hit you]",
        "[I steal the bread?]",
        "[I steal the bread] [I steal the bread]",
        "[Ты сказал, что я хватаю топор и бью кузнеца]",
        "[Если я хватаю топор и бью кузнеца]",
        "I grab the axe and strike the smith.",
    ] {
        assert!(
            !matches!(intent(q), Some(Check::Theft(_) | Check::Strike)),
            "{q}"
        );
    }
    let mut job = Job::new(
        request("ask", "[I grab the axe and strike the smith.]", &[]),
        true,
    );
    job.check = Some(Check::Strike);
    for count in [0, 1, 2] {
        s.axes = Some(count);
        job.options = Some(s.clone());
        let (line, event) = approach::result(&job, 5).unwrap();
        assert_eq!(event.ends_with(" axe"), count == 1);
        if count == 0 {
            assert_eq!(line, locale::text(true, "check.no_axe"));
        }
    }
    let f = s.facts.as_mut().unwrap();
    f.actor = "fargoth".to_string();
    f.smith = false;
    assert_eq!(
        approach::classify(&job.request, true, Some(&s)),
        Some(Check::Unsupported)
    );
}

#[test]
fn native_outfit_absent_is_different_from_nothing_worn() {
    let mut options =
        Settings::parse("auto||en|||||||||||0|0|1|50,50,0,50|0|6d656c646f72,45,50,0,1,0,0,50")
            .unwrap();
    assert_eq!(
        social::Snapshot::from_menu(&options)
            .unwrap()
            .player
            .appearance,
        0
    );
    options.outfit = Some("-".into());
    let bare = social::Snapshot::from_menu(&options)
        .unwrap()
        .player
        .appearance;
    options.outfit = Some("-;1 8000 100 100 74657374;2 6000 80 100 6c656773".into());
    assert!(
        social::Snapshot::from_menu(&options)
            .unwrap()
            .player
            .appearance
            > bare
    );
    options.outfit = Some("-;1 1 1 90 61;1 1 1 90 61".into());
    assert!(social::Snapshot::from_menu(&options).is_none());
}
