use muster_domain::value::CommandLine;

use crate::cli::failure::error::CliError;

/// The words after `--` that `add`, `set` and `run` take as a command.
#[derive(Clone, Copy, Debug)]
pub struct CommandWords<'a>(pub &'a [String]);

impl CommandWords<'_> {
    /// The command to store.
    ///
    /// A single argument is already a shell expression the user quoted (e.g.
    /// `'npm test && npm run build'`), so it is kept verbatim to preserve
    /// pipelines, redirects, `&&` and variable expansion. Several arguments came
    /// from the shell's own tokenization, so each is re-escaped to keep its
    /// boundary (e.g. `printf '%s\n' 'hello world'`).
    ///
    /// # Errors
    /// Returns [`CliError::InvalidCommand`] when the words cannot be joined into
    /// a shell command, [`CliError::EmptyCommand`] for a blank one, or
    /// [`CliError::TooLong`] for one past the most a command holds.
    pub fn command_line(self) -> Result<CommandLine, CliError> {
        let joined = match self.0 {
            [expression] => expression.clone(),
            _ => shlex::try_join(self.0.iter().map(String::as_str))
                .map_err(|_| CliError::InvalidCommand)?,
        };
        CommandLine::try_new(joined.as_str()).map_err(|error| CliError::command(&joined, &error))
    }
}

#[cfg(test)]
mod tests {
    use muster_domain::value::COMMAND_MAX_CHARS;

    use super::*;

    /// The words, owned.
    fn words(raw: &[&str]) -> Vec<String> {
        raw.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn several_words_keep_their_boundaries() {
        let argv = words(&["printf", "%s\n", "hello world"]);
        let rebuilt = CommandWords(&argv).command_line().unwrap();

        assert_eq!(shlex::split(rebuilt.as_ref()).unwrap(), argv);
        assert_ne!(rebuilt.as_ref(), argv.join(" "));
    }

    #[test]
    fn a_single_argument_is_kept_as_a_shell_expression() {
        assert_eq!(
            CommandWords(&words(&["npm test && npm run build"]))
                .command_line()
                .unwrap()
                .as_ref(),
            "npm test && npm run build"
        );
    }

    #[test]
    fn a_blank_or_unjoinable_command_is_refused() {
        assert!(matches!(
            CommandWords(&words(&["  "])).command_line(),
            Err(CliError::EmptyCommand)
        ));
        assert!(matches!(
            CommandWords(&words(&["a", "b\0c"])).command_line(),
            Err(CliError::InvalidCommand)
        ));
    }

    /// A command past the most one holds is refused, naming the limit.
    #[test]
    fn an_overlong_command_is_refused_with_its_limit() {
        let refused = CommandWords(&words(&[&"x".repeat(COMMAND_MAX_CHARS + 1)]))
            .command_line()
            .unwrap_err();

        assert!(matches!(
            refused,
            CliError::TooLong { max: COMMAND_MAX_CHARS, found, .. } if found == COMMAND_MAX_CHARS + 1
        ));
        assert!(refused.to_string().contains(&COMMAND_MAX_CHARS.to_string()));
    }
}
