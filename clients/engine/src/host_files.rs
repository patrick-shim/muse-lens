//! Files that the engine and the desktop apps must read identically. Each app
//! packages its own copy, so the test keeps the copies equal.
pub const BROWSER_PROBE: &str = include_str!("../../mac/Browser/BrowserProbe.js");
pub const TRACE_CONTRACT: &str = include_str!("../../mac/Resources/trace-contract.json");
pub const PROCESSING_MANIFEST: &str = include_str!("../../mac/Resources/native-processing.json");

#[cfg(test)]
mod tests {
    use super::*;
    /// The Windows app still ships its own copies. They must say the same.
    #[test]
    fn windows_app_carries_the_same_files() {
        let lines = |text: &str| text.replace("\r\n", "\n");
        for (name, embedded, copy) in [
            (
                "BrowserProbe.js",
                BROWSER_PROBE,
                include_str!("../../windows/Browser/BrowserProbe.js"),
            ),
            (
                "trace-contract.json",
                TRACE_CONTRACT,
                include_str!("../../windows/Resources/trace-contract.json"),
            ),
            (
                "native-processing.json",
                PROCESSING_MANIFEST,
                include_str!("../../windows/Resources/native-processing.json"),
            ),
        ] {
            assert!(lines(embedded) == lines(copy), "{name} differs");
        }
    }
}
