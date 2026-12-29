//! Files that the engine and the desktop apps must read identically. The apps of both systems
//! package the same ones.
/// The script that reads a page of Instagram. Its parts are one script, in the order of their names.
pub const BROWSER_PROBE: &str = concat!(
    include_str!("../../../shared/Browser/probe/00-begin.js"),
    include_str!("../../../shared/Browser/probe/10-page.js"),
    include_str!("../../../shared/Browser/probe/20-author.js"),
    include_str!("../../../shared/Browser/probe/30-layout.js"),
    include_str!("../../../shared/Browser/probe/31-split-card.js"),
    include_str!("../../../shared/Browser/probe/32-post.js"),
    include_str!("../../../shared/Browser/probe/40-media.js"),
    include_str!("../../../shared/Browser/probe/41-next.js"),
    include_str!("../../../shared/Browser/probe/50-snapshot.js"),
    include_str!("../../../shared/Browser/probe/60-observation.js"),
    include_str!("../../../shared/Browser/probe/61-ownership.js"),
    include_str!("../../../shared/Browser/probe/62-membership.js"),
    include_str!("../../../shared/Browser/probe/70-reveal.js"),
    include_str!("../../../shared/Browser/probe/80-collaborators.js"),
    include_str!("../../../shared/Browser/probe/81-publication.js"),
    include_str!("../../../shared/Browser/probe/99-end.js"),
);
pub const TRACE_CONTRACT: &str = include_str!("../../../shared/Resources/trace-contract.json");
pub const PROCESSING_MANIFEST: &str =
    include_str!("../../../shared/Resources/native-processing.json");

#[cfg(test)]
mod tests {
    use std::fs;

    #[test]
    fn every_part_of_the_probe_is_embedded_in_order() {
        let mut parts: Vec<_> = fs::read_dir("../shared/Browser/probe")
            .unwrap()
            .map(|part| part.unwrap().path())
            .filter(|part| part.extension().is_some_and(|kind| kind == "js"))
            .collect();
        parts.sort();
        let joined: String = parts
            .iter()
            .map(|part| fs::read_to_string(part).unwrap())
            .collect();
        assert!(joined == super::BROWSER_PROBE);
    }
}
