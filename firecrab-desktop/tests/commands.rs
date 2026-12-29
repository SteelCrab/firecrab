//! The command page, without a window, a terminal or a web server.

use std::collections::BTreeSet;

use firecrab_desktop::commands::{At, Catalog, Form, Kind, Table, Value};
use firecrab_desktop::host::Host;
use firecrab_desktop::mock::Mock;
use firecrab_desktop::words::{Words, label};

#[cfg(unix)]
#[path = "commands/process.rs"]
mod process;
#[cfg(unix)]
mod program;

const EN: Words = Words::EN;
const KO: Words = Words::KO;
const MAC: &str = include_str!("help/macos-next.txt");
const OLD: &str = include_str!("help/macos-0.4.3.txt");
const LINUX: &str = include_str!("help/linux.txt");
const HELP: [(&str, &str); 4] = [
    ("macos", MAC),
    ("macos", OLD),
    ("windows", include_str!("help/windows.txt")),
    ("linux", LINUX),
];

#[test]
fn stats_has_local_names_and_json_stays_in_the_app() {
    let mut stats = form("vm stats");
    assert_eq!(stats.command.name(KO), "사용량 보기");
    stats.set("--json", "true");
    assert!(!stats.line().needs_terminal());
}

fn form(path: &str) -> Form {
    let catalog = Mock::sample().catalog().unwrap();
    Form::new(catalog.command(path).unwrap())
}

#[test]
fn every_command_and_field_of_each_version_can_be_used() {
    for (system, pages) in HELP {
        let catalog = Catalog::from_pages(system, pages).unwrap();
        let mut expected = BTreeSet::new();
        for page in pages.split("##### firecrab").skip(1) {
            let (path, body) = page.split_once('\n').unwrap();
            let path = path.trim();
            if path.is_empty() || (body.contains("Commands:") && path != "service dev") {
                continue;
            }
            if pages == OLD && path.starts_with("pool ") {
                assert!(catalog.group("pool").is_none());
                assert!(catalog.command(path).is_none());
                continue;
            }
            expected.insert(path);
            let command = catalog
                .command(path)
                .unwrap_or_else(|| panic!("{system} {path}"));
            assert!(command.error.is_none(), "{path}");
            let mut fields = BTreeSet::new();
            for line in body.lines() {
                let first = line.split_whitespace().next().unwrap_or_default();
                let name = if first.ends_with(',') {
                    line.split_whitespace().nth(1).unwrap()
                } else {
                    first.trim_end_matches("...")
                };
                if !(name.starts_with("--") || line.starts_with("  [") || line.starts_with("  <")) {
                    continue;
                }
                match name {
                    "--help" => continue,
                    "--version" if !line.contains("<TAG>") => continue,
                    "--host" | "--api"
                        if matches!(
                            path.split(' ').next().unwrap(),
                            "service"
                                | "folder"
                                | "shell"
                                | "ssh-key"
                                | "host"
                                | "update"
                                | "doctor"
                        ) =>
                    {
                        continue;
                    }
                    "--yes"
                        if matches!(
                            path,
                            "folder add" | "service install" | "service reinstall"
                        ) =>
                    {
                        continue;
                    }
                    "--list" if path == "image import" => continue,
                    // Optional in the help only because of `--list`.
                    "[REFERENCE]" if path == "image import" => {
                        fields.insert("<REFERENCE>");
                        continue;
                    }
                    _ => {}
                }
                fields.insert(name);
            }
            let actual: BTreeSet<_> = command.fields.iter().map(|f| f.name.as_str()).collect();
            assert_eq!(fields, actual, "{system} {path}");
            assert_eq!(fields.len(), command.fields.len());
        }
        let actual: BTreeSet<_> = catalog
            .groups
            .iter()
            .flat_map(|g| g.commands.iter().map(|c| c.path.as_str()))
            .collect();
        assert_eq!(expected, actual, "{system}");
    }
}

#[test]
fn each_named_command_is_real_and_has_both_names() {
    let ko: serde_json::Value = serde_json::from_str(include_str!("../src/lang/ko.json")).unwrap();
    let en: serde_json::Value = serde_json::from_str(include_str!("../src/lang/en.json")).unwrap();
    let names: serde_json::Value =
        serde_json::from_str(include_str!("../src/commands/names.json")).unwrap();
    let catalogs =
        HELP.map(|(system, pages)| (system, Catalog::from_pages(system, pages).unwrap()));
    for title in names["commands"].as_array().unwrap() {
        let key = title["path"].as_str().unwrap();
        let (os, path) = key.split_once(':').unwrap_or(("", key));
        assert!(
            catalogs.iter().any(|(system, c)| {
                (os.is_empty() || system == &os)
                    && c.command(path).is_some_and(|cmd| {
                        cmd.name(KO) == ko[title["title"].as_str().unwrap()]
                            && cmd.name(EN) == en[title["title"].as_str().unwrap()]
                            && !cmd.name(KO).is_empty()
                            && !cmd.name(EN).is_empty()
                    })
            }),
            "{key}"
        );
    }
}

const NEW: &str = "##### firecrab
Usage: /a path/firecrab [OPTIONS] <COMMAND>
Commands:
  ai  Outside
  vm  Machines
  help  Help
##### firecrab vm
Usage: firecrab.exe vm <COMMAND>
Commands:
  later  More [alias: x]
  lost   Could not load [alias: l]
##### firecrab vm later
Usage: firecrab vm later <COMMAND>
Commands:
  add  New
##### firecrab vm later add
New command
Usage: /a path/firecrab vm later add [OPTIONS] <--one <ONE>|--two <TWO>> <FILES>...
Arguments:
  <FILES>...  Input files
Options:
  -a, --one <ONE>  Choose one [possible values: a, b]
      --two <TWO>  Or two
      --color
          Use color.

          In the output only. [alias: --colour]
      --format <FMT>  Name [default: a b]
  -V, --version  Version
  -h, --help  Help
";

#[test]
fn a_new_command_works_and_an_unreadable_page_keeps_its_place() {
    let c = Catalog::from_pages("windows", NEW).unwrap();
    assert_eq!(c.groups.len(), 1);
    let commands = &c.groups[0].commands;
    assert_eq!(commands.len(), 2);
    let cmd = &commands[0];
    assert_eq!(cmd.name(KO), "vm later add");
    assert_eq!(cmd.about(KO), "New command");
    assert_eq!(cmd.kind, Kind::Change);
    let mut f = Form::new(cmd);
    assert_eq!(f.fields().len(), 5);
    assert_eq!(f.field("--one").unwrap().short.as_deref(), Some("-a"));
    assert_eq!(
        f.field("--color").unwrap().help(KO),
        "Use color.\n\nIn the output only."
    );
    assert_eq!(f.field("--format").unwrap().default.as_deref(), Some("a b"));
    assert!(!f.check());
    assert_eq!(f.field("--one").unwrap().problem, Some(label::ONE_OF));
    f.set("<FILES>", "file\n-other");
    f.set("--one", "a");
    f.set("--two", "b");
    assert!(!f.check());
    f.set("--two", "");
    f.flag("--color", true);
    assert!(f.check());
    assert_eq!(
        f.line().args,
        [
            "vm", "later", "add", "--one", "a", "--color", "--", "file", "-other"
        ]
    );
    assert_eq!(commands[1].about(EN), "Could not load");
    assert!(commands[1].error.is_some());
    assert!(!Form::new(&commands[1]).check());
    assert!(Catalog::read("linux", |_| Err("missing".into())).is_err());
}

#[test]
fn a_preview_omits_defaults_and_repeats_each_option_in_order() {
    let mut f = form("vm create");
    assert_eq!(
        f.first()
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["--name", "--template", "--network"]
    );
    assert_eq!(
        f.more()
            .iter()
            .rev()
            .take(3)
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["--api", "--host", "--json"]
    );
    assert_eq!(f.field("--cpu").unwrap().default.as_deref(), Some("1"));
    assert_eq!(
        f.field("--egress").unwrap().choices[1].detail,
        "Permit only gateway-local services such as DHCP and DNS"
    );
    assert_eq!(f.line().args, ["vm", "create"]);
    f.set("--name", "한 글");
    f.set("--env", "A=one two\n\nB=$HOME\n-x");
    f.flag("--json", true);
    assert_eq!(
        f.line().args,
        [
            "vm",
            "create",
            "--name",
            "한 글",
            "--env",
            "A=one two",
            "--env",
            "B=$HOME",
            "--env=-x",
            "--json"
        ]
    );
    f.set("--cpu", "many");
    f.set("--egress", "outside");
    f.set("--name", "a\nb");
    f.set("--ram", "\0");
    assert!(!f.check());
    for (name, problem) in [
        ("--cpu", label::ENTER_NUMBER),
        ("--name", label::ONE_LINE),
        ("--egress", label::FROM_LIST),
        ("--ram", label::NO_NUL),
        ("--network", label::ENTER_VALUE),
    ] {
        assert_eq!(f.field(name).unwrap().problem, Some(problem));
    }
}

#[test]
fn a_pasted_command_quotes_only_what_the_shell_needs() {
    let mut f = form("service shell");
    f.set(
        "[COMMAND]",
        r#"echo "it's a test" '이름' a\ b "" '$HOME' -n"#,
    );
    assert!(f.check());
    let line = f.line();
    assert_eq!(
        line.args,
        [
            "service",
            "shell",
            "--",
            "echo",
            "it's a test",
            "이름",
            "a b",
            "",
            "$HOME",
            "-n"
        ]
    );
    assert_eq!(
        line.shown_for(false),
        r#"firecrab service shell -- echo 'it'\''s a test' 이름 'a b' '' '$HOME' -n"#
    );
    assert_eq!(
        line.shown_for(true),
        r#"firecrab --% service shell -- echo "it's a test" 이름 "a b" "" $HOME -n"#
    );
    f.set("[COMMAND]", "'oops");
    assert!(!f.check());
    let mut f = form("image inspect");
    f.set("<REFERENCE>", "-a");
    assert_eq!(f.line().args, ["image", "inspect", "--", "-a"]);
}

#[test]
fn pasted_words_survive_powershell_quotes_and_zsh_expansion() {
    let mut f = form("service shell");
    f.set("[COMMAND]", "it’s ‘quoted’ =ls");
    assert_eq!(
        f.line().shown_for(true),
        "firecrab service shell -- 'it’’s' '‘‘quoted’’' =ls"
    );
    assert!(f.line().shown_for(false).ends_with(" '=ls'"));
    f.set("[COMMAND]", r#"'a"b' 'C:\two words\'"#);
    assert_eq!(
        f.line().shown_for(true),
        r#"firecrab --% service shell -- "a\"b" "C:\two words\\""#
    );
}

#[test]
fn an_import_can_be_checked_before_the_alias_appears_in_the_list() {
    let mut f = form("image import-status");
    assert_eq!(f.field("<ALIAS>").unwrap().kind, Value::Text);
    f.set("<ALIAS>", "pending");
    assert!(f.check());
    assert_eq!(
        form("image delete").field("<ALIAS>").unwrap().kind,
        Value::Image
    );
}

#[test]
fn a_local_command_never_offers_sandboxes_from_the_selected_host() {
    let mock = Mock::sample();
    let mut catalog = mock.catalog().unwrap();
    let hosts = Table::read("host list", "NAME\tURL\tCURRENT\nwork\thttps://work\t*", "").unwrap();
    for (api, hosts) in [
        (None, hosts),
        (Some("https://work".into()), Table::default()),
    ] {
        catalog.destinations(api, &hosts);
        for (path, name) in [("shell", "[NAME]"), ("folder add", "--sandbox")] {
            let mut f = Form::new(catalog.command(path).unwrap());
            let field = f.field(name).unwrap();
            assert_eq!(field.kind, Value::Text);
            assert_eq!(
                field.help(EN),
                "Type the name of a sandbox on this computer."
            );
            assert_eq!(field.help(KO), "이 컴퓨터의 샌드박스 이름을 입력하세요.");
            assert!(
                mock.choices_of(Value::Vm, &At::default(), &f)
                    .unwrap()
                    .is_empty()
            );
            f.set(name, "-wrong");
            assert!(!f.check());
            assert!(f.field(name).unwrap().problem.is_some());
        }
    }
    catalog.destinations(None, &Table::default());
    assert_eq!(
        catalog.command("shell").unwrap().fields[0].kind,
        Value::VmOrText
    );
}

#[test]
fn shell_name_help_offers_ubuntu_when_folders_are_unavailable() {
    for folder in [true, false] {
        let mock = Mock::sample();
        mock.state
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .abilities
            .folder = folder;
        let catalog = mock.catalog().unwrap();
        let form = Form::new(catalog.command("shell").unwrap());
        let name = form.field("[NAME]").unwrap();
        for (words, plain) in [
            (EN, "Leave it empty to use ubuntu."),
            (KO, "비워 두면 ubuntu를 씁니다."),
        ] {
            let expected = if folder {
                words.t("option.shell:[NAME].help")
            } else {
                plain
            };
            assert_eq!(name.help(words), expected);
        }
    }
}

#[test]
fn typed_sandbox_names_cannot_start_with_a_dash() {
    let mut f = form("shell");
    f.set("[NAME]", "--help");
    assert!(!f.check());
    f.set("[NAME]", "my-vm");
    assert!(f.check());
    let mut f = form("vm stop");
    f.set_choices(Value::Vm, Err("offline".into()));
    f.set("<VM>", "-n");
    assert!(!f.check());
    for path in ["vm create", "vm run"] {
        let mut f = form(path);
        f.set("--name", "-dev");
        assert!(!f.check());
        assert!(f.field("--name").unwrap().problem.is_some());
    }
}

#[test]
fn folder_support_controls_the_search_results_and_command_warnings() {
    for folder in [false, true] {
        let mock = Mock::sample();
        mock.state
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .abilities
            .folder = folder;
        let catalog = mock.catalog().unwrap();
        assert_eq!(catalog.group("folder").is_some(), folder);
        assert_eq!(catalog.command("folder list").is_some(), folder);
        assert_eq!(
            catalog
                .find(EN, "folder list")
                .iter()
                .any(|c| c.path == "folder list"),
            folder
        );
        let command = Form::new(catalog.command("vm delete").unwrap());
        for words in [EN, KO] {
            assert_eq!(
                command
                    .warning(words)
                    .unwrap()
                    .contains(words.of(label::FOLDER_LOSS)),
                folder
            );
        }
    }
}

#[test]
fn the_service_questions_and_folder_warning_match_the_operating_system() {
    let start = form("service start");
    assert_eq!(start.command.kind, Kind::Danger);
    assert!(start.warning(EN).unwrap().contains("All running sandboxes"));
    assert!(start.warning(KO).unwrap().contains("다시 시작"));
    assert!(
        form("vm delete")
            .warning(EN)
            .unwrap()
            .contains("connected folders")
    );
    assert!(form("vm delete").warning(KO).unwrap().contains("연결 폴더"));
    let windows = Catalog::from_pages("windows", HELP[2].1).unwrap();
    let repair = Form::new(windows.command("service repair").unwrap());
    assert!(
        repair
            .warning(EN)
            .unwrap()
            .contains("PowerShell as administrator")
    );
    assert!(
        repair
            .warning(KO)
            .unwrap()
            .contains("관리자 권한 PowerShell")
    );
    assert!(
        !Form::new(windows.command("vm delete").unwrap())
            .warning(EN)
            .unwrap()
            .contains("Mac")
    );
    assert_eq!(windows.command("service start").unwrap().kind, Kind::Change);
}

#[test]
fn the_development_service_explains_the_source_folder_and_confirms_a_restore() {
    let mut f = form("service dev");
    let source = f.field("--source").unwrap();
    assert!(source.help(KO).contains("홈 폴더"));
    assert!(source.help(EN).contains("home folder"));
    let before = f.warning(EN);
    f.flag("--restore", true);
    assert_eq!(f.field("--restore").unwrap().kind, Value::DangerFlag);
    assert_ne!(before, f.warning(EN));
}

#[test]
fn old_commands_keep_their_translated_options_and_input_types() {
    let old = Catalog::from_pages("macos", OLD).unwrap();
    let dev = Form::new(old.command("service dev").unwrap());
    let linux = LINUX.replacen(
        "      --no-deps ",
        "      --dashboard-dir <DIR>  Dashboard build to install alongside --bin-dir\n      --no-frontend          Skip the dashboard\n      --no-deps ",
        1,
    );
    let old_linux = Catalog::from_pages("linux", &linux).unwrap();
    let install = Form::new(old_linux.command("service install").unwrap());
    for (form, name, kind) in [
        (&dev, "--dashboard-only", Value::Flag),
        (&dev, "--connect-source", Value::Folder),
        (&dev, "--port", Value::Number),
        (&install, "--dashboard-dir", Value::Folder),
        (&install, "--no-frontend", Value::Flag),
    ] {
        let field = form.field(name).unwrap();
        assert_eq!(field.kind, kind);
        assert_ne!(field.label(EN), name);
        assert_ne!(field.label(KO), field.label(EN));
    }
}

#[test]
fn an_image_download_asks_for_the_image_with_an_old_or_a_new_command() {
    for (pages, wait) in [(MAC, true), (OLD, false)] {
        let catalog = Catalog::from_pages("macos", pages).unwrap();
        let mut f = Form::new(catalog.command("image import").unwrap());
        let image = f.field("<REFERENCE>").unwrap();
        assert!(image.required);
        assert_eq!(image.label(EN), "Image reference");
        assert!(f.field("[REFERENCE]").is_none() && f.field("--list").is_none());
        assert_eq!(f.field("--wait").is_some(), wait);
        assert!(!f.check());
        f.set("<REFERENCE>", "alpine:3.22");
        assert!(f.check());
        if wait {
            assert_ne!(f.field("--wait").unwrap().label(EN), "--wait");
            f.flag("--wait", true);
            assert_eq!(f.line().args, ["image", "import", "--wait", "alpine:3.22"]);
        }
    }
}

#[test]
fn linux_accepts_a_typed_libc_and_shows_the_supported_names() {
    let catalog = Catalog::from_pages("linux", LINUX).unwrap();
    let mut f = Form::new(catalog.command("service install").unwrap());
    let libc = f.field("--libc").unwrap();
    assert_eq!(libc.kind, Value::Text);
    assert_eq!(libc.help(KO), "gnu, glibc, musl 중 하나");
    assert_eq!(libc.help(EN), "gnu, glibc or musl");
    f.set("--libc", "glibc");
    assert!(f.check());
}

#[test]
fn empty_settings_lines_still_open_the_interactive_terminal() {
    let mut f = form("service settings");
    f.set("--set", "\n\r\n");
    assert_eq!(f.line().args, ["service", "settings"]);
    assert!(f.needs_terminal());
    assert!(f.line().needs_terminal());
    f.set("--set", "-name=value");
    assert!(!f.line().needs_terminal());
}

#[test]
fn the_question_and_the_terminal_depend_on_the_command_and_its_values() {
    let mut f = form("service uninstall");
    assert!(f.field("--host").is_none());
    let before = f.warning(EN).unwrap();
    f.flag("--purge", true);
    assert!(f.warning(EN).unwrap().starts_with(&before));
    assert!(f.warning(KO).unwrap().contains("디스크"));
    let mut f = form("folder add");
    assert!(!f.check());
    assert!(f.field("--yes").is_none());
    f.set("[PATH]", "/one two");
    assert_eq!(f.line().args, ["folder", "add", "--yes", "/one two"]);
    assert!(form("service install").field("--yes").is_none());
    assert!(form("shell").field("--yes").is_some());
    let mut f = form("service settings");
    assert!(f.needs_terminal());
    f.flag("--json", true);
    assert!(!f.needs_terminal());
    f.flag("--json", false);
    f.set("--set", "one=1\ntwo=2");
    assert!(!f.needs_terminal());
    let linux = Mock::basic().catalog().unwrap();
    assert!(linux.command("shell").is_none());
    assert_eq!(linux.command("service stop").unwrap().kind, Kind::Terminal);
    let mut update = Form::new(linux.command("update").unwrap());
    assert!(update.warning(EN).is_none());
    update.flag("--apply", true);
    assert!(update.warning(EN).is_some());
    assert!(update.line().needs_terminal());
    assert_eq!(update.line().shown(), "sudo firecrab update --apply");
}

#[path = "commands/state.rs"]
mod state;

#[test]
fn short_indented_help_and_long_options_stay_with_their_fields() {
    let pages = "##### firecrab
Usage: firecrab.exe <COMMAND>
Commands:
  vm
      Show groups
##### firecrab vm
Usage: firecrab.exe vm <COMMAND>
Commands:
  extra
      Add a thing
##### firecrab vm extra
Usage: firecrab.exe vm extra <FILE> --mode <MODE>
Arguments:
  <FILE>
      The path.
Options:
  -m, --mode <MODE>
      Select a mode.
      [possible values: a, b]
  -f, --force
      Always run.
";
    let c = Catalog::from_pages("windows", pages).unwrap();
    let cmd = c.command("vm extra").unwrap();
    let f = Form::new(cmd);
    assert_eq!(f.fields().len(), 3);
    assert_eq!(f.field("<FILE>").unwrap().help(EN), "The path.");
    assert_eq!(f.field("--mode").unwrap().choices[1].value, "b");
    assert!(f.field("--mode").unwrap().required);
    assert_eq!(f.field("--force").unwrap().help(EN), "Always run.");
    assert_eq!(c.group("sandbox").unwrap().commands.len(), 1);
}

#[test]
fn linux_uses_the_full_program_path_for_an_update_and_keeps_the_install_tag() {
    use firecrab_desktop::cli::Cli;
    let linux = Mock::basic().catalog().unwrap();
    let install = Form::new(linux.command("service install").unwrap());
    assert_eq!(install.field("--version").unwrap().placeholder, "<TAG>");
    let mut f = Form::new(linux.command("update").unwrap());
    f.flag("--apply", true);
    let here = std::env::current_dir()
        .unwrap()
        .join("a folder")
        .join("firecrab");
    let command = Cli::at(here.clone()).command(&f.line()).unwrap();
    assert_eq!(command.get_program(), "sudo");
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [here.as_os_str(), "update".as_ref(), "--apply".as_ref()]
    );
}

#[test]
fn only_json_with_a_sandbox_needs_a_terminal() {
    let catalog = Mock::sample().catalog().unwrap();
    for (path, terminal) in [
        ("vm list", true),
        ("vm create", true),
        ("vm run", true),
        ("vm start", true),
        ("vm stop", true),
        ("vm pause", true),
        ("vm resume", true),
        ("vm delete", false),
        ("vm logs", false),
    ] {
        let mut f = Form::new(catalog.command(path).unwrap());
        assert!(!f.needs_terminal(), "{path}");
        f.flag("--json", true);
        assert_eq!(f.needs_terminal(), terminal, "{path}");
        assert_eq!(f.line().needs_terminal(), terminal, "{path}");
    }
}

#[test]
fn the_command_page_explains_downloads_and_environment_values() {
    let catalog = Mock::sample().catalog().unwrap();
    let command = |path| catalog.command(path).unwrap();
    assert_eq!(command("image import").name(KO), "이미지 내려받기");
    assert_eq!(command("image import").name(EN), "Download an image");
    assert_eq!(command("image import-status").name(KO), "내려받기 상태");
    assert_eq!(
        command("service doctor").name(EN),
        "Check the service on this computer"
    );
    for path in ["image import", "image import-status"] {
        assert!(command(path).about(EN).to_lowercase().contains("download"));
        let f = Form::new(command(path));
        assert!(f.field("--json").unwrap().help(EN).contains("download"));
    }
    let delete = Form::new(command("image delete"));
    assert!(delete.warning(EN).unwrap().contains("download it again"));
    assert!(
        delete
            .warning(KO)
            .unwrap()
            .contains("다시 내려받아야 합니다.")
    );
    let f = Form::new(command("vm list"));
    assert_eq!(
        f.field("--json").unwrap().help(EN),
        "The values of environment variables are shown too."
    );
}

#[test]
fn the_github_form_can_show_a_key_or_run_one_action_at_a_time() {
    let mut f = form("ssh-key github");
    f.set("<SANDBOX>", "dev");
    f.set_choices(Value::Vm, Err(String::new()));
    assert!(f.check());
    assert_eq!(f.line().args, ["ssh-key", "github", "dev"]);
    assert!(f.warning(EN).is_none());
    f.flag("--remove", true);
    assert!(f.check());
    assert!(f.warning(EN).unwrap().contains("dev"));
    f.flag("--new", true);
    assert!(!f.check());
    assert!(f.field("--host").is_none() && f.field("--api").is_none());
}

#[test]
fn updating_a_sandbox_repeats_networks_and_never_captures_json_with_guest_environment() {
    let mut edit = form("vm update");
    edit.set("<VM>", "dev");
    edit.set("--network", "lab,internet=off\noffice,address=10.20.0.7");
    edit.set("--restart", "true");
    let line = edit.line();
    assert_eq!(line.args.iter().filter(|a| *a == "--network").count(), 2);
    assert!(line.args.iter().any(|a| a == "--restart"));
    assert!(!line.needs_terminal());
    for mut form in [edit, form("vm show")] {
        form.set("--json", "true");
        assert!(form.line().needs_terminal());
    }
}

#[test]
fn ssh_forms_keep_interactive_inputs_out_of_command_previews() {
    let mut f = form("ssh-key new");
    f.set("[NAME]", "-work");
    f.flag("--passphrase", true);
    assert!(f.needs_terminal());
    assert!(f.line().args.ends_with(&["--".into(), "-work".into()]));
    let mut gh = form("ssh-key github");
    gh.set("<SANDBOX>", "dev");
    gh.set("--import", "desk");
    assert!(gh.needs_terminal());
    assert!(gh.warning(EN).unwrap().contains("dev"));
    gh.flag("--new", true);
    assert!(!gh.check());
}

#[test]
fn ssh_forms_repeat_sandbox_names_and_reject_conflicting_choices() {
    let mut on = form("ssh-key on");
    on.set("<KEY>", "Laptop");
    on.set("--sandbox", "dev\nweb-test");
    assert!(on.check());
    assert_eq!(
        on.line().args,
        [
            "ssh-key",
            "on",
            "--sandbox",
            "dev",
            "--sandbox",
            "web-test",
            "Laptop"
        ]
    );
    on.flag("--all", true);
    assert!(!on.check());
    let mut make = form("ssh-key new");
    make.flag("--passphrase", true);
    make.flag("--passphrase-stdin", true);
    assert!(!make.check());
    let mut github = form("ssh-key github");
    github.set("<SANDBOX>", "dev");
    github.flag("--new", true);
    assert!(github.needs_terminal());
}
