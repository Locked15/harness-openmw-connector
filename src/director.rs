use serde::Deserialize;
use std::time::Duration;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    pub character_id: String,
    pub distance_meters: f64,
}

impl Actor {
    pub fn nearby(&self) -> bool {
        !self.character_id.is_empty() && (0.0..15.0).contains(&self.distance_meters)
    }
}

/// Resolve against a fresh snapshot. Never turn an invalid ID into a nearest-neighbour guess.
pub fn select<'a>(
    actors: &'a [Actor],
    named: Option<&str>,
    aim: Option<&str>,
    last: Option<&str>,
    classify: impl FnOnce() -> Option<String>,
) -> Option<&'a str> {
    let mut nearby = actors
        .iter()
        .filter(|a| a.nearby())
        .map(|a| a.character_id.as_str());
    let first = nearby.next()?;
    let candidate = named.or(aim).or(last);
    let selected;
    let id = if let Some(value) = candidate {
        value
    } else if nearby.next().is_none() {
        first
    } else {
        selected = classify()?;
        selected.as_str()
    };
    let mut valid = actors.iter().filter(|a| a.nearby() && a.character_id == id);
    let target = valid.next()?;
    valid
        .next()
        .is_none()
        .then_some(target.character_id.as_str())
}

#[derive(Default)]
pub struct Slots {
    busy_until: [Duration; 10],
    next: usize,
}
impl Slots {
    pub fn reserve(&mut self, now: Duration, duration: Duration) -> Option<String> {
        let i = (0..10)
            .map(|d| (d + self.next) % 10)
            .find(|&i| self.busy_until[i] <= now)?;
        self.busy_until[i] = now + duration;
        self.next = (i + 1) % 10;
        Some(format!("voice_{:03}.mp3", i + 1))
    }
}

#[derive(Default)]
pub struct Ambient {
    remaining: u8,
    player: bool,
}
impl Ambient {
    pub fn begin(&mut self) {
        if !self.player {
            self.remaining = 2;
        }
    }
    pub fn take_line(&mut self) -> bool {
        if self.remaining == 0 || self.player {
            return false;
        }
        self.remaining -= 1;
        true
    }
    pub fn player_start(&mut self) {
        self.player = true;
        self.remaining = 0;
    }
    pub fn player_stop(&mut self) {
        self.player = false;
    }
}

#[derive(PartialEq, Debug, Clone, Copy)]
pub enum Intent {
    Follow,
    Stop,
    Travel,
    Transfer,
    Attack,
    Talk,
}
#[derive(PartialEq, Debug)]
pub enum Decision {
    Deny,
    Dialogue,
    Probe(&'static str),
}
pub fn decide(intent: Intent, allow_follow: bool, actor: &Actor) -> Decision {
    if !actor.nearby() {
        return Decision::Deny;
    }
    match intent {
        Intent::Follow if allow_follow => Decision::Probe("NpcStartFollowCharacter"),
        Intent::Stop if allow_follow => Decision::Probe("NpcStopFollowCharacter"),
        Intent::Talk => Decision::Dialogue,
        _ => Decision::Deny,
    }
}

/// Offline evidence gate. A Lua ACK alone carries none of this information.
pub struct Observation<'a> {
    pub npc: &'a str,
    pub epoch: u64,
    pub id: u64,
    pub follows_player: bool,
    pub displacement: f64,
}
pub struct Pending<'a> {
    pub npc: &'a str,
    pub epoch: u64,
    pub id: u64,
    pub intent: Intent,
    pub deadline: Duration,
}
impl Pending<'_> {
    pub fn confirm(self, now: Duration, after: Observation<'_>) -> bool {
        if self.epoch != after.epoch
            || self.id != after.id
            || self.npc != after.npc
            || now >= self.deadline
            || !after.displacement.is_finite()
        {
            return false;
        }
        match self.intent {
            Intent::Follow => after.follows_player && after.displacement > 0.1,
            Intent::Stop => !after.follows_player && (0.0..=0.1).contains(&after.displacement),
            _ => false,
        }
    }
}
