use super::{
    candidate::Candidate, detect_source::DetectSource, source_folder::SourceFolder,
    suggested_names::SuggestedNames,
};

/// The makefile names `make` looks for.
const MAKEFILES: &[&str] = &["GNUmakefile", "makefile", "Makefile"];
/// Targets suggested by name.
const SUGGESTED: SuggestedNames = SuggestedNames {
    words: &["dev", "serve", "watch", "start", "run"],
    prefixes: &[],
};
/// The program that makes a target.
const MAKE: &str = "make";
/// Ends a rule's targets.
const RULE_END: char = ':';
/// What follows the colon of an assignment (`:=`) or a double-colon rule.
const NOT_A_PLAIN_RULE: [char; 2] = ['=', ':'];
/// Marks a special target such as `.PHONY`.
const SPECIAL_PREFIX: char = '.';
/// Opens a multi-line variable definition.
const DEFINE: &str = "define";
/// Closes a multi-line variable definition.
const ENDEF: &str = "endef";
/// Modifiers that may come before `define`.
const DEFINE_MODIFIERS: &[&str] = &["override", "export", "private"];

/// A line of a makefile.
#[derive(Clone, Copy, Debug)]
struct MakefileLine<'a>(&'a str);

impl<'a> MakefileLine<'a> {
    /// The plain targets a rule line declares.
    fn targets(self) -> Vec<&'a str> {
        let starts_a_rule = self
            .0
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric() || first == '_');
        let Some((before, after)) = self.0.split_once(RULE_END).filter(|_| starts_a_rule) else {
            return Vec::new();
        };
        if after.starts_with(NOT_A_PLAIN_RULE) || before.contains(['=', '$', '%']) {
            return Vec::new();
        }
        before
            .split_whitespace()
            .filter(|target| {
                !target.starts_with(SPECIAL_PREFIX)
                    && target.chars().all(|character| {
                        character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '.')
                    })
            })
            .collect()
    }
}

impl SourceFolder<'_> {
    /// One candidate per plain target at column 0 of the makefile, outside any
    /// `define ... endef` block: no special `.`-target, no pattern, no
    /// assignment.
    pub fn make_targets(self) -> Vec<Candidate> {
        let Some(text) = self.read_first(MAKEFILES) else {
            return Vec::new();
        };
        let mut depth: usize = 0;
        text.lines()
            .filter(|line| {
                let words: Vec<&str> = line
                    .split_whitespace()
                    .skip_while(|word| DEFINE_MODIFIERS.contains(word))
                    .collect();
                match words.first() {
                    Some(&DEFINE) => {
                        depth += 1;
                        false
                    },
                    Some(&ENDEF) if depth > 0 => {
                        depth -= 1;
                        false
                    },
                    Some(_) | None => depth == 0,
                }
            })
            .flat_map(|line| MakefileLine(line).targets())
            .filter_map(|target| {
                Candidate::offered(DetectSource::Makefile, target, &format!("{MAKE} {target}"))
                    .map(|candidate| candidate.with_suggested(SUGGESTED.suggest(target)))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    /// Plain targets become `make <target>`; special targets, patterns,
    /// assignments and recipe lines do not.
    #[test]
    fn plain_targets_are_offered() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("Makefile"),
            ".PHONY: dev test\nCC := gcc\nOUT = bin\n%.o: %.c\n\tcc $<\ndev: build\n\t./run\ntest lint:\n\tcargo test\n",
        )
        .unwrap();

        let found: Vec<(String, bool)> = SourceFolder(dir.path())
            .make_targets()
            .iter()
            .map(|candidate| (candidate.command().to_string(), candidate.suggested()))
            .collect();
        assert_eq!(found, vec![
            ("make dev".to_string(), true),
            ("make test".to_string(), false),
            ("make lint".to_string(), false),
        ]);
    }

    /// A rule-shaped line inside a `define ... endef` block, nested or with
    /// a modifier, is part of a variable and not offered.
    #[test]
    fn targets_inside_a_define_block_are_not_offered() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("Makefile"),
            "define RULE\ngenerated: x\ndefine INNER\ninner: y\nendef\nstill: z\nendef\noverride define OTHER =\nother: w\nendef # done\nserve:\n\t./serve\n",
        )
        .unwrap();

        let found: Vec<String> = SourceFolder(dir.path())
            .make_targets()
            .iter()
            .map(|candidate| candidate.command().to_string())
            .collect();
        assert_eq!(found, vec!["make serve".to_string()]);
    }
}
