use muster_domain::{coordination::LedgerEntry, value::printable};
use serde_json::{Value, json};

/// The version of the document format.
const DOCUMENT_VERSION: u8 = 1;

/// `entry` as the document of a comment: what it is and who wrote it, then
/// what it says. A document formats, links and mentions only through nodes
/// of its own, so the text needs no escaping.
pub(super) fn comment_document(entry: &LedgerEntry) -> Value {
    json!({
        "version": DOCUMENT_VERSION,
        "type": "doc",
        "content": [
            {
                "type": "paragraph",
                "content": [
                    {
                        "type": "text",
                        "text": entry.kind().to_string(),
                        "marks": [{ "type": "strong" }],
                    },
                    { "type": "text", "text": format!(" by {} (muster)", entry.agent()) },
                ],
            },
            { "type": "paragraph", "content": lines(entry.detail().as_ref()) },
        ],
    })
}

/// The nodes that show `text` with each of its lines kept, a lone carriage
/// return ending one too. An empty line is its break alone, since a text node
/// must not be empty. Each character that shows as nothing or reorders the rest
/// is written out.
fn lines(text: &str) -> Vec<Value> {
    text.replace("\r\n", "\n")
        .split(['\n', '\r'])
        .enumerate()
        .flat_map(|(place, line)| {
            let ended = (place > 0).then(|| json!({ "type": "hardBreak" }));
            let shown =
                (!line.is_empty()).then(|| json!({ "type": "text", "text": printable(line) }));
            ended.into_iter().chain(shown)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines keep their breaks, an empty one holds no text node, and markup
    /// stays text.
    #[test]
    fn text_keeps_its_lines_and_stays_text() {
        assert_eq!(lines("@ana *x*\n\n  b"), [
            json!({ "type": "text", "text": "@ana *x*" }),
            json!({ "type": "hardBreak" }),
            json!({ "type": "hardBreak" }),
            json!({ "type": "text", "text": "  b" }),
        ]);
        assert_eq!(lines("a\r\nb"), lines("a\nb"));
        assert_eq!(lines("a\rb"), lines("a\nb"));
        assert_eq!(lines("a\u{202e}b"), [
            json!({ "type": "text", "text": "a\\u{202e}b" })
        ]);
    }
}
