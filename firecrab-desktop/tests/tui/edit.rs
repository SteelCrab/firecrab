use super::*;

#[test]
fn the_overview_uses_arrows_to_edit_and_return_to_save() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    let _ = screen(&mut app);
    keys(&mut app, &[Char('e'), Down, Left, Esc]);
    assert_eq!(mock.snapshot().unwrap().vms[0].cpu, 4);
    keys(&mut app, &[Char('e'), Down, Left, Enter]);
    assert!(screen(&mut app).contains("Applies on restart"));
    assert_eq!(mock.snapshot().unwrap().vms[0].cpu, 4);
    keys(&mut app, &[Char('r'), Char('y')]);
    assert_eq!(mock.snapshot().unwrap().vms[0].cpu, 2);
}

#[test]
fn published_ports_can_be_added_and_removed_in_the_terminal() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    let _ = screen(&mut app);
    keys(
        &mut app,
        &[Char('p'), Char('+'), Tab, Char('8'), Char('0'), Enter],
    );
    let state = mock.snapshot().unwrap();
    let rule = state.vms[0].port_forwards[0];
    assert_eq!((rule.host, rule.guest), (80, 80));
    keys(&mut app, &[Char('d'), Esc]);
    assert!(mock.snapshot().unwrap().vms[0].port_forwards.is_empty());
}

#[test]
fn network_keys_add_and_remove_an_attachment_before_restarting() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    let _ = screen(&mut app);
    key(&mut app, Char('a'));
    let networks = screen(&mut app);
    let row = networks
        .lines()
        .find(|r| r.contains("172.31.240.10"))
        .unwrap();
    assert!(
        row.split_once("172.31.240.10")
            .unwrap()
            .1
            .trim_start()
            .starts_with("On")
    );
    keys(&mut app, &[Char('+'), Enter]);
    assert!(screen(&mut app).contains("lab"));
    keys(&mut app, &[Down, Char('d')]);
    assert!(screen(&mut app).contains("lab"));
    keys(&mut app, &[Char('d'), Esc]);
    assert!(!screen(&mut app).contains("Applies on restart"));
    assert_eq!(
        mock.snapshot().unwrap().vms[0]
            .networks
            .as_ref()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn saving_controls_do_not_cover_the_logo() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    let before = text(&draw(&mut app, 91, 37));
    key(&mut app, Char('e'));
    let after = text(&draw(&mut app, 91, 37));
    let left = |s: &str| {
        s.lines()
            .skip(3)
            .take(9)
            .map(|line| {
                line.chars()
                    .take(25)
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(left(&before), left(&after));
}

#[test]
fn clicking_the_cpu_stepper_changes_only_the_cpu() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    let _ = screen(&mut app);
    key(&mut app, Char('e'));
    let shown = screen(&mut app);
    let (y, line) = shown
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("cores"))
        .unwrap();
    let x = line.split_once('−').unwrap().0.chars().count();
    click(&mut app, x as u16, y as u16);
    let shown = screen(&mut app);
    assert!(shown.lines().nth(y).unwrap().contains('3'), "{shown}");
    assert!(shown.contains("Enter Save"));
}

#[test]
fn clicking_save_in_the_editor_keeps_the_terminal_closed() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    let _ = screen(&mut app);
    keys(&mut app, &[Char('e'), Down, Left]);
    let content = screen(&mut app);
    let (y, x) = content
        .lines()
        .enumerate()
        .find_map(|(y, line)| {
            let (start, _) = line.split_once("Enter Save")?;
            Some((y, start.chars().count()))
        })
        .unwrap();
    assert!(matches!(
        click(&mut app, x as u16, y as u16),
        Effect::Redraw
    ));
    assert!(screen(&mut app).contains("Applies on restart"));
}

#[test]
fn copy_on_an_unpublished_server_never_exposes_a_port() {
    let mut mock = Mock::sample();
    mock.listeners = "LISTEN 0 1 *:3000 *:*".into();
    let (mock, mut app) = open(mock, Store::sample(), false);
    let _ = screen(&mut app);
    key(&mut app, Char('p'));
    assert!(screen(&mut app).contains("3000"));
    key(&mut app, Char('c'));
    assert!(mock.snapshot().unwrap().vms[0].port_forwards.is_empty());
    key(&mut app, Enter);
    assert_eq!(mock.snapshot().unwrap().vms[0].port_forwards[0].guest, 3000);
}

#[test]
fn a_terminal_form_only_offers_to_save_a_valid_change() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    let _ = screen(&mut app);
    key(&mut app, Char('e'));
    assert!(!screen(&mut app).contains("Enter Save"));
    keys(&mut app, &[Down, Left]);
    assert!(screen(&mut app).contains("Enter Save"));
    keys(&mut app, &[Esc, Char('p'), Char('+'), Tab, Char('0')]);
    assert!(!screen(&mut app).contains("Enter Add"));
    keys(&mut app, &[Backspace, Char('8'), Char('0')]);
    assert!(screen(&mut app).contains("Enter Add"));
}

#[test]
fn a_service_warning_can_be_closed_from_the_network_panel() {
    let mut mock = Mock::sample();
    mock.update_warnings = vec!["Security group web rule 1 still refers to 10.0.2.5/32".into()];
    let (_, mut app) = open(mock, Store::sample(), false);
    let _ = screen(&mut app);
    keys(
        &mut app,
        &[
            Char('a'),
            Char('+'),
            Enter,
            Esc,
            Char('r'),
            Char('y'),
            Char('a'),
        ],
    );
    assert!(screen(&mut app).contains("Security group web rule 1 still refers to 10.0.2.5/32"));
    key(&mut app, Char('x'));
    assert!(!screen(&mut app).contains("Security group"));
}

#[test]
fn a_stack_card_moves_only_between_cpu_and_memory() {
    let mock = Mock::sample();
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].network_lock =
        Some(firecrab_desktop::session::networks::Lock {
            kind: "stack".into(),
            name: Some("demo".into()),
        });
    let (mock, mut app) = open(mock, Store::sample(), false);
    let _ = screen(&mut app);
    key(&mut app, Char('e'));
    assert!(screen(&mut app).contains("Managed by stack demo"));
    keys(
        &mut app,
        &[Tab, Backspace, Char('2'), Enter, Char('r'), Char('y')],
    );
    let state = mock.snapshot().unwrap();
    let vm = &state.vms[0];
    assert_eq!((vm.cpu, vm.ram, vm.disk_gb), (4, 2048, 16));
}

#[test]
fn a_rejected_amount_returns_to_the_memory_field_only_once() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    let _ = screen(&mut app);
    keys(
        &mut app,
        &[Char('e'), Tab, Tab, Tab, Backspace, Char('3'), Enter],
    );
    *mock.failure.lock().unwrap() = Some("program failed\nRAM must be a power of two".into());
    keys(&mut app, &[Char('r'), Char('y')]);
    let rejected = screen(&mut app);
    assert!(
        rejected
            .lines()
            .any(|line| line.contains("Memory") && line.contains("power of two")),
        "{rejected}"
    );
    key(&mut app, Esc);
    assert!(!screen(&mut app).contains("− "));
}

#[test]
fn a_name_conflict_stays_visible_and_highlighted_with_an_invalid_cpu() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    let _ = screen(&mut app);
    keys(&mut app, &[Char('e'), Backspace, Backspace, Backspace]);
    app.event(Event::Paste("legacy".into()));
    let issue = Words::EN.t("sandbox.name_taken");
    assert!(screen(&mut app).contains(issue));
    keys(&mut app, &[Tab, Tab, Backspace]);
    let buf = draw(&mut app, 80, 24);
    let page = text(&buf);
    let (y, x) = page
        .lines()
        .enumerate()
        .find_map(|(y, row)| Some((y, row.split_once(issue)?.0.width())))
        .unwrap_or_else(|| panic!("{page}"));
    assert!(!buf[(x as u16, y as u16)].modifier.contains(Modifier::DIM));
    assert!(page.contains("Enter 1–8"));
}
