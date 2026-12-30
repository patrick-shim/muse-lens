//! How a command tells what it found, or why it failed.
use super::*;

/// What a library found, as facts and as the line that a person sees.
pub(super) fn encoded(found: &impl serde::Serialize) -> Result<(serde_json::Value, String)> {
    let failed = |_| Error::internal("Encoding failed.");
    let facts = serde_json::to_value(found).map_err(failed)?;
    Ok((facts, serde_json::to_string(found).map_err(failed)?))
}
/// The same with the name of the result, as COMMANDS.md asks for.
pub(super) fn named(out: &Out, result: &str, found: &impl serde::Serialize) -> Result<()> {
    let (mut facts, line) = encoded(found)?;
    facts["result"] = result.into();
    out.tell(&facts, || format!("{result} {line}"));
    Ok(())
}
pub(super) fn report(out: &Out, found: &impl serde::Serialize) -> Result<()> {
    let (facts, line) = encoded(found)?;
    out.tell(&facts, || line);
    Ok(())
}
/// The exit of a command tells the kind of its failure. COMMANDS.md has the list.
pub(super) fn failure(error: Error) -> Failure {
    let exit = match error.kind {
        ErrorKind::Invalid => Exit::Usage,
        ErrorKind::Unavailable => Exit::Away,
        _ => Exit::Refused,
    };
    Failure::new(exit, error.code, error.message)
}
