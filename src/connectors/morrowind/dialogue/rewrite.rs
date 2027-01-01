//! A displayed native INFO is the only source of facts. No action index,
//! service, state change, or fallback prose belongs to this response.
use super::{Answer, Job, Settings, language, lines, locale};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

// The native bridge normally supplies plain visible text. Older senders can
// preserve explicit OpenMW topic links, including trailing pseudo-asterisks.
fn visible(info: &str) -> Option<String> {
    let mut rest = info;
    let mut result = String::new();
    while let Some((before, after)) = rest.split_once('@') {
        result.push_str(before);
        let (label, tail) = after.split_once('#')?;
        let label = label.trim_end_matches('\x7f');
        if !lines::plain(label) {
            return None;
        }
        result.push_str(label);
        rest = tail;
    }
    result.push_str(rest);
    let result = result.replace(['\n', '\r', '\t'], " ");
    (lines::plain(&result) && result.chars().count() <= 500).then_some(result)
}

fn numbers(s: &str) -> Vec<&str> {
    s.split(|c: char| !c.is_numeric())
        .filter(|w| !w.is_empty())
        .collect()
}

fn contains(words: &str, phrase: &str) -> bool {
    format!(" {words} ").contains(&format!(" {phrase} "))
}

// Interior capitals are conservative name anchors. The bilingual glossary
// below separately handles translated and inflected in-game names.
fn names_preserved(source: &str, other: &str, glossary: &[&str]) -> bool {
    source.split(['.', '!', '?', '…']).all(|sentence| {
        sentence
            .split(|c: char| !c.is_alphabetic())
            .filter(|s| !s.is_empty())
            .skip(1)
            .filter(|s| s.starts_with(char::is_uppercase) && s.chars().count() > 1)
            .all(|s| {
                let word = locale::normalize(s);
                contains(other, &word)
                    || glossary.iter().any(|alias| {
                        alias.split_whitespace().any(|term| {
                            term.strip_suffix('*')
                                .map_or(term == word, |prefix| word.starts_with(prefix))
                        })
                    })
            })
    })
}

fn denied(words: &str) -> bool {
    locale::mentions(words, "guard.negative") || locale::mentions(words, "rewrite.denial")
}

// Do not let a paraphrase move an exception from one rule to another.
// Unknown or ambiguous renderings leave the clickable original intact.
fn preserves_rules(info: &str, text: &str) -> bool {
    let source = locale::normalize(info);
    if !denied(&source) && !locale::mentions(&source, "rewrite.fact.defense") {
        return true;
    }
    let rules = |line: &str| {
        let mut result = std::collections::BTreeSet::new();
        for clause in line.split(['.', '!', '?', ';', '…']) {
            let words = locale::normalize(clause);
            let exception = locale::mentions(&words, "rewrite.exception")
                && locale::mentions(&words, "rewrite.fact.defense");
            for rule in locale::keys("rewrite.rule.") {
                if locale::mentions(&words, rule) {
                    result.insert((rule, exception, denied(&words) || exception));
                }
            }
        }
        result
    };
    rules(info) == rules(text)
}

pub(super) fn grounded(job: &Job, text: &str) -> bool {
    let Some(info) = visible(&job.request.original) else {
        return false;
    };
    let source = locale::normalize(&info);
    let reply = locale::normalize(text);
    if reply.is_empty()
        || source.is_empty()
        || !language::accepts(job.english, text)
        || text.contains(['*', '|', '/', '\\'])
        || text.split_once(':').is_some_and(|(label, _)| {
            label.split_whitespace().count() <= 4 && !label.ends_with(|c: char| c.is_ascii_digit())
        })
        || contains(&reply, &source)
        || numbers(&info) != numbers(text)
        || denied(&source) != denied(&reply)
        || !preserves_rules(&info, text)
        || locale::mentions(&reply, "rewrite.meta")
        || locale::keys("rewrite.fact.")
            .any(|k| locale::mentions(&source, k) != locale::mentions(&reply, k))
        || locale::keys("offer.")
            .chain(["advice.unsupported", "advice.confession"])
            .any(|k| !locale::mentions(&source, k) && locale::mentions(&reply, k))
    {
        return false;
    }
    let mut glossary = Vec::new();
    // A translated name may itself contain a second protected term.
    let translated = terms(&source, job.english)
        .into_values()
        .map(locale::normalize)
        .collect::<Vec<_>>()
        .join(" ");
    for key in locale::keys("gloss_guard.") {
        let required = locale::mentions(&source, key) || locale::mentions(&translated, key);
        if required != locale::mentions(&reply, key) {
            return false;
        }
        if required {
            glossary.extend(locale::terms(key));
        }
    }
    names_preserved(&info, &reply, &glossary) && names_preserved(text, &source, &glossary)
}

fn terms(words: &str, english: bool) -> std::collections::BTreeMap<&'static str, &'static str> {
    locale::keys("gloss_guard.")
        .filter(|key| locale::mentions(words, key))
        .map(|guard| {
            let id = &guard["gloss_guard.".len()..];
            let mut key = format!("gloss.{id}");
            if locale::text(true, &key).is_empty() {
                key = format!("name.{id}");
            }
            (locale::text(true, &key), locale::text(english, &key))
        })
        .collect()
}

pub(super) fn render(
    job: &Job,
    budget: &mut lines::Budget,
    mut complete: impl FnMut(&str, Value, Duration) -> Option<String>,
) -> Answer {
    let fallback = || Answer::local(job);
    if job.native && !job.options.as_ref().is_some_and(Settings::allows_rewrite) {
        return fallback();
    }
    let Some(info) = visible(&job.request.original) else {
        return fallback();
    };
    let words = locale::normalize(&info);
    let glossary = terms(&words, job.english);
    // Context may guide tone, not supply claims. Only allow public scene
    // fields, never serialize class, hidden evidence or numeric statistics.
    let scene = serde_json::from_str::<Value>(&job.request.context).unwrap_or_default();
    let location = scene["location"]
        .as_str()
        .filter(|s| s.len() <= 128 && lines::plain(s));
    let tone = job.style.map(|[_, _, _, d]| match d {
        ..=30 => "reserved",
        70.. => "warm",
        _ => "neutral",
    });
    let appearance = job
        .options
        .as_ref()
        .and_then(|o| o.outfit.as_ref())
        .and(job.request.state.as_ref())
        .map(|s| s.reaction());
    let mut history: Vec<_> = job
        .history
        .iter()
        .rev()
        .take(2)
        .filter(|(q, a)| q.len() + a.len() <= 1024 && lines::plain(q) && lines::plain(a))
        .map(|(q, a)| json!({"visitor":q,"npc":a}))
        .collect();
    history.reverse();
    let data = json!({
        "name": locale::npc_name(job.english,&job.request.npc),
        "query":job.request.query,
        "original":info,
        "required_terms":glossary,
        "context":{"location":location,"tone":tone,"visible_impression":appearance},
        "prior_exchanges":history,
    });
    let mut prompt = locale::text(job.english, "rewrite.prompt").to_owned();
    for attempt in 0..2 {
        let remaining = job.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero()
            || (attempt > 0 && remaining < Duration::from_millis(1000))
            || !budget.reserve()
        {
            break;
        }
        println!("dialogue kind=rewrite live_attempt={}", budget.attempts);
        let Some(line) = complete(&prompt, data.clone(), remaining) else {
            break;
        };
        if Instant::now() >= job.deadline {
            break;
        }
        if lines::valid(job, &line) {
            return Answer {
                text: line,
                source: "live",
            };
        }
        // Only a rejected, nonempty paraphrase can trigger one fresh attempt.
        // Never feed the rejected model output back into the context.
        if !job.native || line.trim().is_empty() {
            break;
        }
        prompt.push(' ');
        prompt.push_str(locale::text(job.english, "rewrite.retry"));
    }
    fallback()
}

#[cfg(test)]
mod tests {
    use super::super::{Adapter, Memory, Worker, decode, snapshot, tests::request};
    use super::*;
    use std::{
        fmt::Write as _,
        fs,
        sync::{Arc, mpsc},
    };

    fn hex(value: &str) -> String {
        let mut s = String::new();
        for b in value.bytes() {
            write!(s, "{b:02x}").unwrap();
        }
        s
    }

    fn envelope(id: u64, query: &str, info: &str, options: &str, receipt: &str) -> String {
        format!(
            "{id}\nrewrite\n{}\n{}\n{}\n\n{receipt}options.v1 {}\n",
            hex("Darvame Hleran"),
            hex(query),
            hex(info),
            hex(options)
        )
    }

    fn flags(mode: &str, rewrite: &str) -> String {
        let mut f = [""; 20];
        f[0] = mode;
        f[2] = "en";
        f[14] = rewrite;
        f[16] = "35,40,0,20";
        f[17] = "0";
        f[19] = "1:31";
        f.join("|")
    }

    #[test]
    fn only_a_displayed_rewrite_can_be_remembered() {
        // Substitute the worker channels, never start a provider or open a profile.
        let (outgoing, jobs) = mpsc::sync_channel::<Arc<Job>>(1);
        let (answers, incoming) = mpsc::channel();
        let mut adapter = Adapter {
            live: true,
            library: true,
            english: true,
            outgoing,
            incoming,
            _worker: Worker(None),
            native_history: Default::default(),
            world: Default::default(),
            seen: Default::default(),
            pending: None,
            awaiting_receipt: Default::default(),
        };
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let mut memory = Memory::open(":memory:").unwrap();
        let info = "I go to @Balmora\x7f# every morning.";
        let query = "Как добраться до Балморы?";
        let output = "Я езжу в Балмору по утрам.";
        let send = |adapter: &mut Adapter, memory: &mut Memory, body: &str| {
            fs::write(dir.join("request.txt"), body).unwrap();
            adapter.poll(dir, memory).unwrap();
        };
        for (i, config) in [(1, flags("auto", "0")), (2, flags("offline", "1"))] {
            send(
                &mut adapter,
                &mut memory,
                &envelope(i, query, info, &config, ""),
            );
            assert_eq!(
                snapshot(&dir.join("response.txt")).unwrap(),
                format!("{i}\n-1\n\n")
            );
            assert!(jobs.try_recv().is_err());
        }
        let config = flags("auto", "1");
        send(
            &mut adapter,
            &mut memory,
            &envelope(3, query, info, &config, ""),
        );
        let job = jobs.try_recv().unwrap();
        assert!(!job.english && job.index.is_none() && job.check.is_none());
        let reply = render(&job, &mut lines::Budget::new(Some(1)), |system, data, _| {
            assert_eq!(system, locale::text(false, "rewrite.prompt"));
            assert_eq!(data["original"], "I go to Balmora every morning.");
            assert_eq!(data["query"], query);
            assert_eq!(data["required_terms"]["Balmora"], "Балмора");
            assert_eq!(data["context"]["tone"], "reserved");
            Some(output.into())
        });
        assert_eq!(reply.source, "live");
        answers.send(("3".into(), reply, 0)).unwrap();
        adapter.poll(dir, &mut memory).unwrap();
        let response = snapshot(&dir.join("response.txt")).unwrap();
        assert_eq!(response.lines().count(), 3);
        assert!(response.starts_with("3\n-1\n"));
        assert_eq!(
            decode(response.lines().nth(2).unwrap(), 2048).unwrap(),
            output
        );
        assert!(adapter.native_history.recent(&memory).unwrap().is_empty());
        send(
            &mut adapter,
            &mut memory,
            &envelope(4, "[I attack you]", info, &config, "receipt.v1 3\n"),
        );
        let job = jobs.try_recv().unwrap();
        assert!(job.index.is_none() && job.check.is_none() && job.english);
        assert_eq!(job.history, [(query.to_owned(), output.to_owned())]);
        send(
            &mut adapter,
            &mut memory,
            &envelope(5, "", info, &config, "receipt.v1 3\n"),
        );
        let old = jobs.try_recv().unwrap();
        assert!(old.english && old.request.query.is_empty() && old.history == job.history);
    }

    #[test]
    fn background_is_bounded_and_only_the_info_supplies_facts() {
        let mut j = Job::new(request("rewrite", "Tell me about Balmora.", &[]), true);
        j.request.original = "They say Fargoth lives north of @Balmora#.".into();
        j.request.context =
            json!({"location":"Seyda Neen","class":"hidden","stats":[733]}).to_string();
        j.history = vec![
            ("distant".into(), "old".into()),
            ("Hi".into(), "Welcome.".into()),
            ("Any news?".into(), "Ask the locals.".into()),
        ];
        let answer = render(&j, &mut lines::Budget::new(None), |_, data, _| {
            assert_eq!(data["context"]["location"], "Seyda Neen");
            assert_eq!(data["prior_exchanges"].as_array().unwrap().len(), 2);
            assert_eq!(data["prior_exchanges"][0]["visitor"], "Hi");
            assert!(!data.to_string().contains("hidden"));
            assert!(!data.to_string().contains("733"));
            Some("I hear Fargoth lives just north of Balmora.".into())
        });
        assert_eq!(answer.source, "live");
        for bad in [
            "I hear Meldor lives just north of Balmora.",
            "I hear Fargoth lives south of Balmora.",
            "Fargoth lives north of Balmora.",
            "I hear Fargoth lives north of Vivec.",
            "They say Fargoth lives north of Balmora!",
            "Traveler, they say Fargoth lives north of Balmora.",
            "They say Fargoth lives north of Balmora. I can train you.",
            "NPC: I hear Fargoth lives north of Balmora.",
            "I hear Fargoth lives north of Balmora. [attack]",
        ] {
            assert!(!lines::valid(&j, bad), "{bad}");
        }
    }

    #[test]
    fn translated_links_keep_the_same_people_and_places() {
        let mut job = Job::new(request("rewrite", "Где Фаргот?", &[]), false);
        job.request.original = "I met @Fargoth# in @Balmora#.".into();
        assert!(lines::valid(&job, "В Балморе я встретил Фаргота."));
        assert!(!lines::valid(&job, "В Балморе я встретил Аррилла."));
        job.request.original = "I am a caravaner.".into();
        assert!(lines::valid(&job, "Я погонщик силт-страйдера."));
    }

    #[test]
    fn native_retry_preserves_original_and_never_relaxes_limits() {
        let mut j = Job::new(request("rewrite", "Who keeps order?", &[]), true);
        j.native = true;
        j.options = Some(Settings::parse(flags("auto", "1").rsplit_once('|').unwrap().0).unwrap());
        j.request.original = "The Imperial Legion keeps order in the Empire.".into();
        let mut budget = lines::Budget::new(Some(2));
        let mut i = 0;
        let result = render(&j, &mut budget, |_, data, _| {
            assert_eq!(data["original"], j.request.original);
            assert!(!data.to_string().contains("outside"));
            i += 1;
            Some(
                if i == 1 {
                    "Ask the man outside."
                } else {
                    "In the Empire, the Imperial Legion keeps order."
                }
                .to_owned(),
            )
        });
        assert_eq!(i, 2);
        assert_eq!(result.source, "live");
        let mut budget = lines::Budget::new(Some(1));
        assert!(
            render(&j, &mut budget, |_, _, _| Some("Ask a guard.".into()))
                .text
                .is_empty()
        );
        assert_eq!(budget.attempts, 1);
        let mut budget = lines::Budget::new(None);
        assert!(render(&j, &mut budget, |_, _, _| None).text.is_empty());
        assert_eq!(budget.attempts, 1);
        j.english = false;
        assert!(lines::valid(
            &j,
            "За порядком в Империи следит Имперский легион."
        ));
        assert!(!lines::valid(&j, "За порядком в Империи следит гильдия."));
    }

    #[test]
    fn one_exception_does_not_apply_to_every_prohibition() {
        let mut job = Job::new(request("rewrite", "Which rules apply?", &[]), true);
        job.request.original="Do not steal. Do not fight. Do not kill except in self-defense. If arrested, you choose fines or hard labor.".into();
        assert!(lines::valid(
            &job,
            "Theft and fighting are forbidden. Killing is allowed only in self-defense. Should you be arrested, choose between a fine and hard labor."
        ));
        for bad in [
            "Theft, fighting and killing are forbidden unless in self-defense. If arrested, choose fines or hard labor.",
            "Steal freely. Never fight. Only kill in self-defense. If arrested, choose fines or hard labor.",
            "Theft and fighting are illegal. Never kill except in self-defense. If arrested, pay a fine or face hard labor.",
            "Theft and fighting are illegal. Never kill except in self-defense. If arrested, choose a fine.",
        ] {
            assert!(!lines::valid(&job, bad), "{bad}");
        }
        job.english = false;
        assert!(lines::valid(
            &job,
            "Кражи и драки запрещены. Убивать можно лишь при самообороне. Если попадешься, выбирай штраф или каторгу."
        ));
    }

    #[test]
    fn failure_or_malformed_info_returns_no_extra_line() {
        let mut j = Job::new(request("rewrite", "Travel", &[]), true);
        let mut budget = lines::Budget::new(None);
        for answer in [
            None,
            Some("Pay 20 drakes."),
            Some("I cannot comply."),
            Some("Please pay 21 drakes."),
        ] {
            assert!(
                render(&j, &mut budget, |_, _, _| answer.map(str::to_owned))
                    .text
                    .is_empty()
            );
        }
        assert_eq!(budget.attempts, 4);
        for invalid in [
            "Visit @Balmora",
            "Visit @#.",
            "Visit @@Balmora##.",
            "Use #ff0000.",
        ] {
            j.request.original = invalid.into();
            assert!(render(&j, &mut budget, |_, _, _| panic!()).text.is_empty());
        }
        j.request.original = "Pay 20 drakes.".into();
        j.deadline = Instant::now();
        assert!(render(&j, &mut budget, |_, _, _| panic!()).text.is_empty());
        assert_eq!(budget.attempts, 4);
    }
}
