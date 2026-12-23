use std::str::FromStr;

use serde_yaml_ng::Value as Yaml;

use super::memory_type::MemoryType;

/// Opens and closes a memory file's frontmatter.
const FRONTMATTER_FENCE: &str = "---";
/// The frontmatter key naming a memory's type.
const TYPE_KEY: &str = "type";
/// The frontmatter key Claude Code nests a memory's type under.
const METADATA_KEY: &str = "metadata";
/// Joins the frontmatter's lines again for the YAML parser.
const LINE_BREAK: &str = "\n";
/// The byte order mark an editor may put before the first fence.
const BOM: char = '\u{feff}';

/// The text of a Claude Code memory file.
#[derive(Clone, Copy, Debug)]
pub struct MemoryFile<'a>(pub &'a str);

impl MemoryFile<'_> {
    /// Whether it opens with closed YAML frontmatter declaring a shared
    /// type, such as `type: project`, at its top level or under `metadata`, as
    /// Claude Code writes it, in any case. Frontmatter that is not valid YAML
    /// declares nothing.
    pub fn holds_shared_fact(self) -> bool {
        let Some(yaml) = self
            .frontmatter()
            .and_then(|block| serde_yaml_ng::from_str::<Yaml>(&block).ok())
        else {
            return false;
        };
        [
            yaml.get(TYPE_KEY),
            yaml.get(METADATA_KEY)
                .and_then(|metadata| metadata.get(TYPE_KEY)),
        ]
        .into_iter()
        .flatten()
        .filter_map(Yaml::as_str)
        .filter_map(|kind| MemoryType::from_str(kind.trim()).ok())
        .any(MemoryType::shared)
    }

    /// The lines between the fence opening it, after any byte order mark,
    /// and the unindented fence closing them, so a `---` inside a block scalar
    /// does not end them; none when either is missing.
    fn frontmatter(self) -> Option<String> {
        let mut lines = self.0.trim_start_matches(BOM).lines();
        if lines.next()?.trim() != FRONTMATTER_FENCE {
            return None;
        }
        let mut block: Vec<&str> = Vec::new();
        for line in lines {
            if line.trim_end() == FRONTMATTER_FENCE {
                return Some(block.join(LINE_BREAK));
            }
            block.push(line);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project or reference type at the top level or under `metadata`,
    /// quoted, in any case, with comments or blank lines around it, after a
    /// byte order mark, or in flow style, holds a shared fact. A user or
    /// feedback type, a type deeper or under another key, inside a block
    /// scalar, past the frontmatter or in frontmatter never closed or not
    /// YAML, and text with no frontmatter do not.
    #[test]
    fn project_and_reference_types_hold_shared_facts() {
        for shared in [
            "---\nname: a\ntype: project\n---\nbody",
            "---\nname: a\nmetadata:\n  type: \"reference\"\n---\n",
            "---\ntype: Project\n---\n",
            "---\ntype: project\t# agreed today\n---\n",
            "---\nmetadata: # by claude\n\n  # why\n  type: project\n---\n",
            "---\nmetadata: {type: project}\n---\n",
            "---\ndescription: |\n  ---\ntype: project\n---\nfact",
            "\u{feff}---\ntype: project\n---\n",
        ] {
            assert!(MemoryFile(shared).holds_shared_fact(), "{shared:?}");
        }
        for kept in [
            "---\ntype: feedback\n---\n",
            "---\ntype: user\n---\n",
            "---\nnode_type: project\n---\n",
            "---\nname: a\n---\ntype: project\n",
            "---\ntype: project\n",
            "type: project\n",
            "---\ntype: feedback\nsource:\n  type: reference\n---\n",
            "---\ntype: user\ndescription: |\n  type: project\n---\n",
            "---\nmetadata:\n  type: feedback\n  source:\n    type: project\n---\n",
            "---\ntype: [project\n---\n",
        ] {
            assert!(!MemoryFile(kept).holds_shared_fact(), "{kept:?}");
        }
    }
}
