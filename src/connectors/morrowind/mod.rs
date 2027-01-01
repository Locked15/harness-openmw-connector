pub mod appearance;
pub mod dialogue;
pub mod environment;
pub mod motives;
pub mod negotiation;
pub mod quality;
pub mod willingness;

// A legal legacy record cannot contain a control character. Length-prefix
// the record so delimiters inside either member cannot alias another pair.
pub(crate) fn memory_key(record: &str, instance: Option<&str>) -> String {
    match instance {
        Some(id) => format!("\u{1f}{}:{record}{id}", record.len()),
        None => record.to_owned(),
    }
}
