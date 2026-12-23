use muster_domain::{
    config::{ProcessSpec, Stack},
    value::{ProjectRoot, printable},
};
use muster_protocol::service::{ProcessStatus, ProjectStatus};
use strum::IntoEnumIterator;
use typed_builder::TypedBuilder;

use super::{
    occupancy_note::OccupancyNote, ps_column::PsColumn, ps_context::UNREAD_STACK, ps_shape::PsShape,
};
use crate::cli::status::{COLUMN_GAP, HeldPort, TextTable};

/// Header of the column `ps --commands` adds.
const COMMAND_HEADER: &str = "COMMAND";
/// Opens the line under a `ps` table naming a process that is never started,
/// or why the project's stored processes could not be read.
const NEVER_STARTED_MARK: &str = "! ";
/// Indent of a project's table under its heading in `ps --all`.
const PROJECT_INDENT: &str = "  ";
/// `ps --all` when the service has no project loaded.
const NO_PROJECTS: &str =
    "no projects are loaded; `muster up` in a project folder starts its processes";
/// `ps` of a project with no processes.
const NO_PROCESSES: &str = "no processes; `muster add <name> -- <command>` adds one";
/// Between a blocked process's name and the port it waits for.
const NAME_SEPARATOR: &str = ": ";

/// The `ps --wide` table of the projects listed, every column.
#[derive(Clone, Copy, Debug, TypedBuilder)]
pub struct PsTable<'a> {
    /// What the service runs, by project.
    statuses: &'a [ProjectStatus],
    /// Whether every project is listed, and whether commands are shown.
    shape: PsShape,
    /// The stored stacks of the projects shown.
    stacks: &'a [Stack],
    /// Each project whose stack could not be read, with why.
    unread: &'a [(ProjectRoot, String)],
}

impl PsTable<'_> {
    /// Each project's table under a heading naming the project, its folder
    /// and who is in it; for every project, the tables are indented under
    /// their headings. With commands, each row ends in the process's command
    /// as its project's stored stack holds it. Each process a held port kept
    /// from starting, and each never started for a stored problem, is named
    /// below its table with the fix, and a project whose stack could not be
    /// read says why below its table, so a missing command or problem is
    /// never silent.
    pub fn render(&self) -> String {
        if self.statuses.is_empty() {
            return NO_PROJECTS.to_string();
        }
        self.statuses
            .iter()
            .map(|status| self.project(status))
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// One project's heading, table and the lines below it.
    fn project(&self, status: &ProjectStatus) -> String {
        let root = status.project().root();
        let stack = self
            .stacks
            .iter()
            .find(|stack| stack.project().root() == root);
        let unread = self
            .unread
            .iter()
            .filter(|(unread, _)| unread == root)
            .map(|(_, why)| format!("{UNREAD_STACK}{why}"));
        let problems = stack
            .into_iter()
            .flat_map(|stack| stack.processes())
            .filter_map(ProcessSpec::stored_problem)
            .map(|problem| problem.to_string());
        let marked = unread
            .chain(problems)
            .map(|line| format!("{NEVER_STARTED_MARK}{}", printable(&line)));
        let below: String = Self::blocked_lines(status)
            .into_iter()
            .chain(marked)
            .map(|line| format!("\n{}{line}", self.indent()))
            .collect();
        format!(
            "{}\n{}{below}",
            Self::heading(status),
            self.processes(status, stack)
        )
    }

    /// What each line under a project's heading opens with.
    fn indent(&self) -> &'static str {
        if self.shape.all() { PROJECT_INDENT } else { "" }
    }

    /// The line naming `status`'s project, its folder, and how many shells
    /// are in it or when it stops for want of any.
    fn heading(status: &ProjectStatus) -> String {
        let project = status.project();
        printable(&format!(
            "{}{COLUMN_GAP}{}{}",
            project.name(),
            project.root().as_ref().display(),
            OccupancyNote(status)
        ))
    }

    /// One line per process of `status` a held port kept from starting: the
    /// port, who holds it and, when muster runs the holder, what frees it.
    fn blocked_lines(status: &ProjectStatus) -> Vec<String> {
        status
            .processes()
            .iter()
            .filter_map(|process| {
                let block = process.blocked_on().as_ref()?;
                Some(printable(&format!(
                    "{}{NAME_SEPARATOR}{}",
                    process.name(),
                    HeldPort(block).with_hint(status.project().name())
                )))
            })
            .collect()
    }

    /// The table of one project's processes. With commands, a COMMAND column
    /// shows each process's command in `stack`, empty for a process it does
    /// not hold.
    fn processes(&self, status: &ProjectStatus, stack: Option<&Stack>) -> String {
        if status.processes().is_empty() {
            return format!("{}{NO_PROCESSES}", self.indent());
        }
        let header = PsColumn::iter()
            .map(|column| column.header().to_string())
            .chain(self.shape.commands().then(|| COMMAND_HEADER.to_string()))
            .collect();
        let rows = status
            .processes()
            .iter()
            .map(|process| self.cells(process, stack));
        TextTable::new([header].into_iter().chain(rows).collect()).indented(self.indent())
    }

    /// What `process`'s row shows, its command in `stack` last.
    fn cells(&self, process: &ProcessStatus, stack: Option<&Stack>) -> Vec<String> {
        let command = self.shape.commands().then(|| {
            TextTable::cell(
                stack
                    .and_then(|stack| stack.process(process.name()))
                    .map(|spec| printable(spec.command().as_ref())),
            )
        });
        PsColumn::iter()
            .map(|column| column.cell(process))
            .chain(command)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use muster_domain::{
        config::Environment,
        process::{RestartPolicy, StopPolicy, StopSignal},
        value::{CommandLine, StopGrace},
    };
    use muster_protocol::service::OccupancyStatus;
    use unicode_width::UnicodeWidthStr;

    use super::*;
    use crate::cli::status::{EMPTY_CELL, testing::*};

    /// The table of one project.
    fn one_project() -> PsShape {
        PsShape::builder()
            .all(false)
            .commands(false)
            .wide(true)
            .build()
    }

    /// The table of every project.
    fn every_project() -> PsShape {
        PsShape::builder()
            .all(true)
            .commands(false)
            .wide(true)
            .build()
    }

    /// `shape` with each process's command.
    fn with_commands(shape: PsShape) -> PsShape {
        PsShape::builder()
            .all(shape.all())
            .commands(true)
            .wide(shape.wide())
            .build()
    }

    #[test]
    fn ps_table_snapshot() {
        insta::assert_snapshot!(
            "ps_table",
            PsTable::builder()
                .statuses(&[shop()])
                .shape(one_project())
                .stacks(&[])
                .unread(&[])
                .build()
                .render()
        );
        insta::assert_snapshot!(
            "ps_table_all",
            PsTable::builder()
                .statuses(&[shop(), blog()])
                .shape(every_project())
                .stacks(&[])
                .unread(&[])
                .build()
                .render()
        );
        insta::assert_snapshot!(
            "ps_table_none_loaded",
            PsTable::builder()
                .statuses(&[])
                .shape(every_project())
                .stacks(&[])
                .unread(&[])
                .build()
                .render()
        );
    }

    /// `ps --commands` ends each row in its stored command, made printable,
    /// and an empty cell for a process the stored stack no longer holds.
    #[test]
    fn ps_commands_shows_each_stored_command() {
        let stack = Stack::builder()
            .project(shop_project())
            .processes(vec![
                ProcessSpec::builder()
                    .name(name("dev server"))
                    .command(CommandLine::try_new("npm run dev \u{1b}[2J").unwrap())
                    .environment(Environment::empty())
                    .autostart(true)
                    .restart(RestartPolicy::Never)
                    .stop(
                        StopPolicy::builder()
                            .signal(StopSignal::Terminate)
                            .grace_period(StopGrace::try_new(GRACE).unwrap())
                            .build(),
                    )
                    .build(),
            ])
            .build();

        let rendered = PsTable::builder()
            .statuses(&[shop()])
            .shape(with_commands(one_project()))
            .stacks(&[stack])
            .unread(&[])
            .build()
            .render();

        let lines: Vec<&str> = rendered.lines().collect();
        assert!(lines[1].trim_end().ends_with(COMMAND_HEADER), "{rendered}");
        assert!(lines[2].contains("npm run dev"), "{rendered}");
        assert!(lines[3].trim_end().ends_with(EMPTY_CELL), "{rendered}");
        assert!(
            !rendered.replace('\n', "").chars().any(char::is_control),
            "{rendered:?}"
        );
        assert!(
            !PsTable::builder()
                .statuses(&[shop()])
                .shape(one_project())
                .stacks(&[])
                .unread(&[])
                .build()
                .render()
                .contains(COMMAND_HEADER)
        );
    }

    /// Plain `ps` names the project it lists, so a listing from a nested
    /// folder says which project it is.
    #[test]
    fn plain_ps_names_its_project() {
        let rendered = PsTable::builder()
            .statuses(&[shop()])
            .shape(one_project())
            .stacks(&[])
            .unread(&[])
            .build()
            .render();

        assert_eq!(
            rendered.lines().next(),
            Some("shop  /home/me/shop · 2 shells")
        );
    }

    /// The heading counts the shells in a project, or says when it stops
    /// for want of any, rounded up to the second, and says nothing when
    /// neither applies.
    #[test]
    fn the_heading_names_the_shells_or_the_pending_idle_stop() {
        let heading = |occupancy: OccupancyStatus| {
            let status = ProjectStatus::builder()
                .project(shop_project())
                .processes(vec![])
                .occupancy(occupancy)
                .build();
            PsTable::heading(&status)
        };

        assert_eq!(heading(occupancy(1, None)), "shop  /home/me/shop · 1 shell");
        assert_eq!(
            heading(occupancy(3, None)),
            "shop  /home/me/shop · 3 shells"
        );
        assert_eq!(
            heading(occupancy(0, Some(Duration::from_millis(1_739_001)))),
            "shop  /home/me/shop · idle, stops in 29m"
        );
        assert_eq!(heading(occupancy(0, None)), "shop  /home/me/shop");
    }

    /// Each process a held port kept from starting is named under its table
    /// with who holds the port and what frees it, the holder's command line
    /// made printable.
    #[test]
    fn ps_names_each_blocked_process_and_what_frees_its_port() {
        let rendered = PsTable::builder()
            .statuses(&[shop(), blog()])
            .shape(every_project())
            .stacks(&[])
            .unread(&[])
            .build()
            .render();
        let lines: Vec<&str> = rendered.lines().map(str::trim_start).collect();

        assert!(
            lines.contains(
                &"web: port 5173 is held by project 'admin site', process 'web'; `muster down -p 'admin site'` frees it"
            ),
            "{rendered}"
        );
        assert!(
            lines.contains(
                &"api: port 3000 is held by project 'shop', process 'dev server'; `muster stop 'dev server'` frees it"
            ),
            "{rendered}"
        );
        let outside = lines
            .iter()
            .find(|line| line.starts_with("docs: port 8000 is held by pid 4242 (python3"))
            .expect("the outside holder is named");
        assert!(!outside.contains("muster"), "{outside}");
        assert!(!rendered.contains('\u{1b}'), "{rendered:?}");
    }

    /// A process whose stored directory leaves the root is named under the
    /// table with the fix, the directory escaped, and only in its project.
    #[test]
    fn ps_names_a_process_that_is_never_started() {
        let stack = Stack::builder()
            .project(shop_project())
            .processes(vec![
                ProcessSpec::builder()
                    .name(name("dev server"))
                    .command(CommandLine::try_new("npm run dev").unwrap())
                    .working_dir(Some("../\u{1b}[2J".into()))
                    .environment(Environment::empty())
                    .autostart(true)
                    .restart(RestartPolicy::Never)
                    .stop(
                        StopPolicy::builder()
                            .signal(StopSignal::Terminate)
                            .grace_period(StopGrace::try_new(GRACE).unwrap())
                            .build(),
                    )
                    .build(),
            ])
            .build();

        let rendered = PsTable::builder()
            .statuses(&[shop(), blog()])
            .shape(every_project())
            .stacks(&[stack])
            .unread(&[])
            .build()
            .render();

        let marked: Vec<&str> = rendered
            .lines()
            .filter(|line| line.trim_start().starts_with(NEVER_STARTED_MARK))
            .collect();
        assert_eq!(marked.len(), 1, "{rendered}");
        assert!(marked[0].contains("'dev server'"), "{rendered}");
        assert!(marked[0].contains("--no-cwd"), "{rendered}");
        assert!(!rendered.contains('\u{1b}'), "{rendered:?}");
        assert!(
            rendered.find(marked[0]) < rendered.find("blog"),
            "{rendered}"
        );
    }

    /// A project whose stored processes could not be read says so under its
    /// own table, naming the failure escaped, so a missing command or
    /// stored problem is never silent.
    #[test]
    fn ps_names_a_stack_it_could_not_read() {
        let unread = [(
            shop().project().root().clone(),
            "the database is locked\u{1b}[2J".to_string(),
        )];

        let rendered = PsTable::builder()
            .statuses(&[shop(), blog()])
            .shape(with_commands(every_project()))
            .stacks(&[])
            .unread(&unread)
            .build()
            .render();

        let marked: Vec<&str> = rendered
            .lines()
            .filter(|line| line.trim_start().starts_with(NEVER_STARTED_MARK))
            .collect();
        assert_eq!(marked.len(), 1, "{rendered}");
        assert!(marked[0].contains(UNREAD_STACK), "{rendered}");
        assert!(marked[0].contains("the database is locked"), "{rendered}");
        assert!(!rendered.contains('\u{1b}'), "{rendered:?}");
        assert!(
            rendered.find(marked[0]) < rendered.find("blog"),
            "{rendered}"
        );
    }

    /// Columns line up by display width, so a name with an accent or a wide
    /// character does not push its row out of line.
    #[test]
    fn ps_columns_align_by_display_width() {
        let rendered = PsTable::builder()
            .statuses(&[shop()])
            .shape(one_project())
            .stacks(&[])
            .unread(&[])
            .build()
            .render();
        let state_column: Vec<usize> = rendered
            .lines()
            .skip(1)
            .take(1 + shop().processes().len())
            .map(|line| {
                let byte = line
                    .find("running")
                    .or_else(|| line.find("failed"))
                    .or_else(|| line.find("starting"))
                    .or_else(|| line.find("blocked"))
                    .or_else(|| line.find("STATE"))
                    .unwrap();
                UnicodeWidthStr::width(&line[..byte])
            })
            .collect();
        assert!(
            state_column.windows(2).all(|pair| pair[0] == pair[1]),
            "{rendered}"
        );
    }
}
