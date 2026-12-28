//! The commands about muster itself: `config`, `service`, `doctor`, the
//! prompt hook and completions.

use std::{env, path::PathBuf};

use directories::{BaseDirs, ProjectDirs};
use muster_client::{ServiceClient, SettingView, SettingsView, this_binary};
use muster_domain::constants::{APP_NAME, MUSTER_SHELL_ENV};
use muster_os::private_dir::state_dir;

use super::{dispatcher::Dispatcher, machine_wide::MachineWide};
use crate::{
    cli::{
        command_line::{CommandName, cli_ports::CliPorts, completions::CompletionShell},
        config::{config_command::SettingsTable, config_subcommand::ConfigCommand},
        diagnose::{doctor_view::DoctorView, probe::Probe, probes::LegacyFiles},
        hook::hooked_shell::{ExportedShell, HOOK_SEARCH_DEPTH},
        present::{answer_form::AnswerForm, or_end::OrEnd, output::Output, presenter::Presenter},
        rows::{report::Report, row::Row, row_kind::RowKind},
        service::{service_command::ServiceCommand, service_stopped::ServiceStopped},
        status::{ServiceStop, Title},
    },
    shell::HookShell,
};

/// Environment variable naming the user's shell, for the completions probe.
const SHELL_ENV: &str = "SHELL";
/// Environment variable controlling the XDG configuration root.
const XDG_CONFIG_HOME_ENV: &str = "XDG_CONFIG_HOME";
/// XDG configuration root under home when the environment does not override.
const XDG_CONFIG_HOME_DEFAULT: &str = ".config";

impl Dispatcher<'_> {
    /// `muster config`: the list, one value, or a change.
    pub(super) fn config(&self, command: Option<ConfigCommand>, json: bool) {
        MachineWide::Settings.refuse_project(self.invocation, json);
        match command {
            None | Some(ConfigCommand::List) => match self.invocation.settings() {
                Ok(settings) => AnswerForm::of(json).print(&SettingsView::from(&settings), |_| {
                    Output::Line(&SettingsTable(&settings).to_string()).emit();
                }),
                Err(error) => AnswerForm::of(json).fail(&error),
            },
            Some(ConfigCommand::Get { key }) => match self.invocation.settings() {
                Ok(settings) => {
                    let view = SettingView::of(&settings, key);
                    AnswerForm::of(json).print(&view, |view| Output::Line(view.value()).emit());
                },
                Err(error) => AnswerForm::of(json).fail(&error),
            },
            Some(ConfigCommand::Set { key, value }) => {
                let presenter = Presenter::detect(json);
                match self.invocation.set_setting(key, &value) {
                    Ok(view) => {
                        AnswerForm::of(json)
                            .print(&view, |view| presenter.show(&Report::from(view)).or_end());
                    },
                    Err(error) => AnswerForm::of(json).fail(&error),
                }
            },
        }
    }

    /// Shows or stops the service, never starting it.
    pub(super) fn service(&self, command: ServiceCommand) {
        match command {
            ServiceCommand::Status { json } => {
                MachineWide::Service.refuse_project(self.invocation, json);
                match self.invocation.service().status() {
                    Ok(status) => {
                        AnswerForm::of(json)
                            .print(&status, |status| Self::show(&Report::from(status)));
                    },
                    Err(error) => AnswerForm::of(json).fail(&error.into()),
                }
            },
            ServiceCommand::Stop { json } => {
                MachineWide::Service.refuse_project(self.invocation, json);
                let presenter = Presenter::detect(json);
                presenter
                    .open(Title::without_project(CommandName::Service))
                    .or_end();
                match self.invocation.service().stop() {
                    Ok(was_running) => {
                        let stopped = ServiceStopped::builder().stopped(was_running).build();
                        AnswerForm::of(json).print(&stopped, |_| {
                            presenter
                                .finish(&Report::from(ServiceStop::from(was_running)))
                                .or_end();
                        });
                    },
                    Err(error) => AnswerForm::of(json).fail_in(presenter, &error.into()),
                }
            },
        }
    }

    /// Runs every doctor probe, prints each line or, with `json`, every probe as
    /// JSON, and exits non-zero if any failed.
    pub(super) fn doctor(&self, json: bool) {
        let opened = self.invocation.ports().open_state();
        let mut probes = vec![Probe::of_database(&opened)];
        if let Ok(store) = &opened {
            let store = store.as_ref();
            probes.push(Probe::of_projects(store));
            probes.push(Probe::of_processes(store, store));
            probes.push(Probe::of_this_folder(&self.invocation.target(store)));
        }
        let config_dir =
            ProjectDirs::from("", "", APP_NAME).map(|dirs| dirs.config_dir().to_path_buf());
        let shell = env::var(SHELL_ENV).ok();
        let home = BaseDirs::new()
            .map(|dirs| dirs.home_dir().to_path_buf())
            .unwrap_or_default();
        // The XDG root the shells actually read: the override when absolute,
        // else the conventional ~/.config.
        let xdg_config = env::var_os(XDG_CONFIG_HOME_ENV)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| home.join(XDG_CONFIG_HOME_DEFAULT));
        probes.push(
            LegacyFiles::builder()
                .state_dir(state_dir().ok().as_deref())
                .config_dir(config_dir.as_deref())
                .xdg_config(xdg_config.is_absolute().then_some(xdg_config.as_path()))
                .build()
                .probe(),
        );
        probes.push(Probe::of_socket(&ServiceClient::socket_dirs()));
        probes.push(Probe::of_completions(shell.as_deref(), &home, &xdg_config));
        probes.push(Probe::of_shell_hook(
            env::var(MUSTER_SHELL_ENV).ok().as_deref(),
            &ExportedShell::ancestors(HOOK_SEARCH_DEPTH),
            shell.as_deref(),
        ));
        let detach = opened
            .as_ref()
            .ok()
            .and_then(|store| store.load().ok())
            .map(|settings| settings.detach_key().clone());
        probes.push(Probe::of_workspace(
            self.invocation.ports().terminal_workspace().as_deref(),
            detach.as_ref(),
        ));
        let view = DoctorView::of(&probes);
        AnswerForm::of(json).finish(view.failed(), &view, |view| {
            Presenter::detect(false).show(&Report::from(view)).or_end();
        });
    }

    /// Prints the prompt hook for `shell`, running this binary.
    pub(super) fn print_hook(ports: &dyn CliPorts, shell: HookShell) {
        match shell.init_script(ports, &this_binary()) {
            Ok(script) => Output::Raw(script.as_bytes()).emit(),
            Err(error) => AnswerForm::Lines.fail(&error),
        }
    }

    /// Prints the shell-specific registration hook lines for completions.
    pub(super) fn completions(shell: CompletionShell) {
        let [hint, line] = shell.registration();
        Self::show(&Report::new(CommandName::Completions.invocation(), vec![
            Row::unlabeled(RowKind::Dim, hint),
            Row::unlabeled(RowKind::Plain, line),
        ]));
    }
}
