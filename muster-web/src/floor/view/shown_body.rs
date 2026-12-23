use muster_os::sanitize::printable_lines;

/// How a line ends in text written on Windows, and the ending it is shown by.
const WINDOWS_LINE_END: &str = "\r\n";
const LINE_END: &str = "\n";

/// `body`, which anyone on the machine may have written, as the page shows
/// it: its lines kept, and every character that hides or reorders text
/// escaped, as the CLI and the MCP tools show it.
pub(super) fn shown_body(body: &str) -> String {
    printable_lines(&body.replace(WINDOWS_LINE_END, LINE_END))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines survive however they end, and a bidi override, a line separator
    /// and a stray carriage return show as what they are.
    #[test]
    fn hidden_characters_are_shown() {
        assert_eq!(shown_body("# Plan\r\n- one"), "# Plan\n- one");
        assert_eq!(
            shown_body("run\u{202e}gpj.exe\u{2028}50%\r100%"),
            "run\\u{202e}gpj.exe\\u{2028}50%\\r100%"
        );
    }
}
