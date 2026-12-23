use muster_domain::coordination::LedgerEntry;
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

/// The nodes that show `text` with each of its lines kept. An empty line is
/// its break alone, since a text node must not be empty.
fn lines(text: &str) -> Vec<Value> {
    text.lines()
        .enumerate()
        .flat_map(|(place, line)| {
            let ended = (place > 0).then(|| json!({ "type": "hardBreak" }));
            let shown = (!line.is_empty()).then(|| json!({ "type": "text", "text": line }));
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
    }
}
