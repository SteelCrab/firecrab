use firecrab_desktop::ai::*;
use std::collections::HashSet;
use std::time::SystemTime;

fn run(t: &mut Talk, e: Event) -> Vec<Order> {
    t.on(e, SystemTime::UNIX_EPOCH)
}
fn shell(s: &str) -> What {
    What::Command {
        line: s.into(),
        folder: ".".into(),
    }
}

#[test]
fn unsupported_shell_syntax_never_hides_a_stricter_row() {
    use Reach::*;
    let cases = [
        ("$'docker' rm web", Container),
        ("$\"docker\" rm web", Container),
        ("echo $[1+$(docker ps)]", Container),
        ("cat <(docker ps)", Container),
        ("cat >(docker rm web)", Container),
        ("bash <<< 'docker rm web'", Container),
        ("cat <<END\n$(docker rm web)\nEND", Container),
        ("cat <<END\n\x60docker rm web\x60\nEND", Container),
        ("eval 'docker rm web'", Container),
        ("source file docker", Container),
        (". file docker", Container),
        ("trap 'docker rm web' EXIT", Container),
        ("alias clean='docker rm web'", Container),
        ("function clean { docker rm web; }", Container),
        ("echo 'docker rm web' | sh", Container),
        ("echo 'docker rm web' | env bash -s", Container),
        ("sh -c -x 'docker rm web'", Container),
        ("sh -c +x 'docker rm web'", Container),
        ("busybox poweroff", Sandbox),
        ("toybox reboot", Sandbox),
        ("python -c 'docker rm web'", Container),
        ("python3 -c 'docker rm web'", Container),
        ("perl -e 'docker rm web'", Container),
        ("ruby -e 'docker rm web'", Container),
        ("node -e 'docker rm web'", Container),
        ("php -r 'docker rm web'", Container),
        ("lua -e 'docker rm web'", Container),
        ("</dev/null docker rm web", Container),
        ("< /dev/null docker rm web", Container),
        ("2>/dev/null socat foo bar", Port),
        ("2> /dev/null socat foo bar", Port),
        ("2>&1 >/dev/null docker rm web", Container),
        ("systemctl --no-block start poweroff.target", Sandbox),
        ("systemctl --force reboot", Sandbox),
        ("systemctl isolate halt.target", Sandbox),
        ("systemctl --now kexec", Sandbox),
        ("systemctl --no-wall soft-reboot", Sandbox),
        ("systemctl start rescue.target", Sandbox),
        ("systemctl --no-block emergency", Sandbox),
        ("eval 'systemctl start emergency.target'", Sandbox),
    ];
    for (i, (line, row)) in cases.into_iter().enumerate() {
        assert!(command(line).reaches.contains(&row), "case {i}");
        for preset in [Preset::Approve, Preset::All] {
            let table = preset.rights();
            assert_eq!(decide(table, &shell(line), &[]), table[row], "case {i}");
        }
    }
}

#[test]
fn literal_program_names_in_ordinary_text_do_not_ask_for_permission() {
    for (i, line) in [
        "grep docker README.md",
        "git commit -m \"remove docker\"",
        "cat <<'EOF'\ndocker rm web\nEOF",
        "cat <<'EOF'\n$(docker rm web)\nEOF",
        "cat <<\\EOF\n$(docker rm web)\nEOF",
        "echo \"$(date)\"",
        "for f in *; do wc -l $f; done",
        "systemctl status --poweroff",
        "cat <<< 'docker rm web'",
        "echo 'docker rm web' | grep sh",
    ]
    .into_iter()
    .enumerate()
    {
        for preset in [Preset::Approve, Preset::All] {
            assert_eq!(
                decide(preset.rights(), &shell(line), &[]),
                Rule::Allow,
                "case {i}"
            );
        }
    }
}
fn request(id: &str) -> Event {
    Event::Asks {
        id: id.into(),
        what: shell("ls"),
        reach: Reach::Command,
    }
}

#[test]
fn each_preset_fills_all_eight_rows() {
    use Rule::*;
    for (p, rows) in [
        (
            Preset::LookOnly,
            [Ask, Block, Block, Block, Block, Block, Block, Block],
        ),
        (Preset::Ask, [Ask; 8]),
        (
            Preset::Approve,
            [Allow, Allow, Allow, Ask, Allow, Allow, Ask, Ask],
        ),
        (
            Preset::All,
            [Allow, Allow, Allow, Allow, Allow, Allow, Allow, Ask],
        ),
    ] {
        let table = p.rights();
        assert_eq!(table.preset(), Some(p));
        assert_eq!(Reach::ALL.map(|r| table[r]), rows);
    }
    let mut table = Rights::default();
    assert_eq!(table.preset(), Some(Preset::Ask));
    table[Reach::Sandbox] = Allow;
    assert_eq!(table.preset(), None);
}

#[test]
fn the_words_of_the_commands_decide_which_rows_apply() {
    use Reach::*;
    let rows = &[
        (
            Command,
            &[
                "echo reboot",
                "printf 'docker rm web'",
                "echo a\\;curl",
                "cat <<END\ndocker restart web\nEND",
                "cat <<-'END'\n\tpoweroff\n\tEND",
                "echo '$(docker rm web)'",
                "echo '\x60reboot\x60'",
                "git status",
                "npm test",
                "apt list",
                "init 3",
                "systemctl restart app",
                "'bad",
                "echo 'a && wget'",
                "ls # ; docker rm web",
                "bad\\",
                "",
                "echo \"x|reboot\"",
            ][..],
        ),
        (
            Container,
            &[
                "sudo -u root /usr/bin/docker restart web",
                "for c in a b; do docker rm $c; done",
                "/bin/bash -lc 'for f in a; do docker rm $f; done'",
                "{ docker stop web; }",
                "! docker rm web",
                "while true; do docker ps; sleep 1; done",
                "if docker ps; then :; fi",
                "if :; then :; elif docker ps; then :; fi",
                "if :; then :; else docker ps; fi",
                "until docker ps; do :; done",
                "coproc docker ps",
                "time docker ps",
                "(docker rm web)",
                "nohup docker compose up -d &",
                "timeout 30 docker stop web",
                "echo web | xargs docker rm -f",
                "nice -n 5 docker rm web",
                "ionice -c 2 -n 1 docker ps",
                "setsid docker ps",
                "stdbuf -o L docker ps",
                "watch -n 2 docker ps",
                "watch docker ps",
                "watch 'docker ps'",
                "bash -lc 'x=\"$(docker volume rm data)\"'",
                "sudo --chdir /tmp docker ps",
                "sudo -U user docker ps",
                "env -S 'docker ps'",
                "env --split-string='docker ps'",
                "sh -s -c 'docker ps'",
                "timeout 60 docker ps",
                "env X=1 docker rm web",
                "flock -w 3 /var/lock/x docker ps",
                "timeout -k 5 60 docker ps",
                "sudo -H docker ps",
                "sudo -n docker ps",
                "sudo -u bob -g staff docker ps",
                "sudo --user=bob docker ps",
                "sudo -p prompt docker ps",
                "sudo -uroot docker ps",
                "sudo --preserve-env docker ps",
                "doas -u root docker ps",
                "command -- docker ps",
                "exec -a name docker ps",
                "sh -iu -c 'docker rm web'",
                "bash -o pipefail -c \"docker rm web\"",
                "bash --norc -c \"docker rm web\"",
                "bash +o pipefail -lc 'docker rm web'",
                "dash -ec 'docker ps'",
                "ash -c 'docker ps'",
                "zsh -ic 'docker ps'",
                "echo \"$(docker rm -f web)\"",
                "echo \x60docker rm web\x60",
                "echo \"\x60docker rm web\x60\"",
                "echo $(echo $(docker ps))",
                "echo $(docker rm web",
                "echo 'docker ps",
                "container=docker; $container ps",
                "cat > README.md <<'EOF'\nDon't forget to run the server.\nEOF\ndocker compose up -d",
                "sh <<EOF\ndocker ps\nEOF",
                "cat <<END | sh\ndocker ps\nEND",
                "find . -name x -exec rm {} \\; && docker restart web",
                "podman stop web",
                "/usr/bin/podbag logs web",
                "true && docker ps",
                "env LANG=ko podman run web",
                "bash -lc 'podbag start web'",
                "bash -c 'echo x; docker rm web'",
                "true|docker stop web",
                "sudo env -u X podman ps",
                "env X=1 sh -c 'docker restart web'",
                "docker volume rm test",
                "docker container start web",
            ][..],
        ),
        (
            Port,
            &[
                "socat TCP-LISTEN:80,fork -",
                "ssh -R 80:localhost:3000 serveo.net",
                "ssh -L 8080:localhost:80 vm",
                "/usr/bin/ssh -D 80 vm",
                "nc -l 80",
                "ncat -l 80",
                "sudo iptables -L",
                "sudo /usr/sbin/nft list ruleset",
            ][..],
        ),
        (
            Internet,
            &[
                "curl x",
                "wget x",
                "git clone a",
                "git pull",
                "git fetch",
                "git push",
                "git -C folder fetch",
                "apt-get -y install a",
                "apk add a",
                "npm i a",
                "pip install a",
                "dnf install a",
                "cargo install a",
                "echo x | wget -",
                "sudo bash -lc 'apt install x'",
                "env A=b git pull",
                "pnpm add a",
            ][..],
        ),
        (
            Sandbox,
            &[
                "poweroff",
                "telinit 0",
                "telinit 6",
                "systemctl shutdown",
                "sudo -iu root reboot",
                "sudo systemctl reboot",
                "/usr/sbin/reboot",
                "sudo -i -u root reboot",
                "sudo --group staff --user root reboot",
                "su -c reboot",
                "su root -c reboot",
                "su -c 'sudo shutdown' user",
                "if true; then poweroff; fi",
                "f() { reboot; }; f",
                "cat <<EOF\nit's\nEOF\npoweroff",
                "bash <<-'EOF'\n\treboot\n\tEOF",
                "out=\"$(sudo reboot)\"",
                "find . -exec rm {} \\; ; sudo reboot",
                "echo $(echo $(echo $(echo $(echo $(echo $(echo $(echo $(echo $(reboot)))))))))",
                "/sbin/reboot",
                "shutdown now",
                "halt",
                "init 0",
                "init 6",
                "systemctl reboot",
                "systemctl halt",
                "systemctl poweroff",
                "sudo reboot",
                "true; shutdown -r",
                "ls\ninit 6",
                "sudo bash -lc 'systemctl reboot'",
                "docker ps && reboot",
            ][..],
        ),
    ];
    assert!(rows.iter().map(|(_, lines)| lines.len()).sum::<usize>() >= 120);
    for &(r, commands) in rows {
        for &s in commands {
            let parsed = command(s);
            assert_eq!(parsed.primary(), r, "{s}");
            if r == Internet {
                assert!(parsed.reaches.contains(&Command));
            }
        }
    }
    assert_eq!(
        shell("sudo docker restart web").touched(),
        What::Container {
            kind: ContainerKind::Container,
            name: "web".into(),
            act: "restart".into()
        }
    );
    let mut table = Preset::All.rights();
    table[Command] = Rule::Block;
    assert_eq!(
        decide(table, &shell("docker ps && wget a ; reboot"), &[]),
        Rule::Block
    );
    assert_eq!(decide(table, &What::Question(vec![]), &[]), Rule::Ask);
}

#[test]
fn the_person_can_change_the_table_while_a_step_finishes() {
    let mut t = Talk::new(Provider::Claude, Preset::All.rights());
    t.say("start");
    run(&mut t, Event::Turn);
    run(&mut t, Event::Step(Step::new("a", shell("pwd"))));
    assert!(t.take().is_empty());
    assert!(run(&mut t, request("a")).is_empty());
    assert!(t.answer("a", Choice::Once).is_empty());
    run(
        &mut t,
        Event::StepEnd {
            id: "a".into(),
            state: StepState::Done,
            code: Some(0),
            took: None,
        },
    );
    t.set_rights(Preset::LookOnly.rights());
    assert!(matches!(
        t.give().as_slice(),
        [
            Order::Add { .. },
            Order::Answer {
                choice: Choice::No,
                ..
            }
        ]
    ));
    assert!(run(&mut t, request("a")).is_empty());
    run(&mut t, Event::End(EndOf::Done));
    assert!(run(&mut t, request("late")).is_empty());
}

#[test]
fn giving_back_before_the_interrupt_finishes_starts_only_one_new_turn() {
    let mut t = Talk::new(Provider::Codex, Rights::default());
    t.say("start");
    run(&mut t, Event::Turn);
    assert_eq!(t.take(), [Order::Stop]);
    assert!(t.give().is_empty());
    assert!(
        matches!(run(&mut t,Event::End(EndOf::Stopped)).as_slice(),[Order::Say{text,..}] if text==RESUME)
    );
    assert!(t.give().is_empty());
    assert_eq!(t.shown().holder, Holder::Agent);
}

#[test]
fn loss_closes_the_question_and_leaves_unfinished_work_unknown() {
    let mut t = Talk::new(Provider::Claude, Rights::default());
    t.say("first");
    run(&mut t, Event::Step(Step::new("id", shell("ls"))));
    run(&mut t, request("a"));
    t.say("second");
    assert!(run(&mut t, Event::End(EndOf::Lost)).is_empty());
    assert_eq!(t.shown().waiting, ["second"]);
    assert!(
        matches!(&t.shown().items[..],[_,Item::Step(s),Item::Ask(a),Item::Note(Note::Lost)] if s.state==StepState::Unknown && a.state==AskState::Unanswered)
    );
    assert!(t.answer("a", Choice::Once).is_empty());
    assert_eq!(t.say("resume").len(), 1);
    assert!(run(&mut t, Event::End(EndOf::Done)).is_empty());
    assert_eq!(t.shown().waiting, ["second"]);
}

#[test]
fn a_secret_reply_only_goes_to_the_program() {
    let mut t = Talk::new(Provider::Claude, Preset::All.rights());
    t.say("first");
    run(
        &mut t,
        Event::Asks {
            id: "q".into(),
            what: What::Question(vec![Query {
                id: "1".into(),
                secret: true,
                free: true,
                ..Query::default()
            }]),
            reach: Reach::Command,
        },
    );
    assert!(t.answer("q", Choice::Always).is_empty());
    let answer = t.answer(
        "q",
        Choice::Told(vec![("1".into(), vec!["private value".into()])]),
    );
    assert_eq!(answer.len(), 1);
    assert!(!format!("{answer:?}").contains("private value"));
    assert!(
        !serde_json::to_string(t.shown())
            .unwrap()
            .contains("private value")
    );
}
#[test]
fn mixed_events_never_answer_a_request_twice_or_ask_without_a_question() {
    let mut seed = 12345u64;
    let mut answered = HashSet::new();
    let mut t = Talk::new(Provider::Claude, Rights::default());
    for i in 0..20_000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let id = (i / 20 + (seed >> 40) % 8).to_string();
        let orders = match (seed >> 16) % 16 {
            0 => t.say("go"),
            1 => t.take(),
            2 => t.give(),
            3 => t.stop(),
            4 => run(&mut t, Event::End(EndOf::Lost)),
            5 => run(&mut t, Event::End(EndOf::Done)),
            6 => run(&mut t, Event::Withdrawn { id }),
            7 => t.answer(&id, Choice::Always),
            8 => t.answer(&id, Choice::No),
            9 => run(&mut t, Event::Turn),
            10 => run(&mut t, Event::Step(Step::new(id, shell("ls")))),
            11 => {
                t.set_rights(Preset::Ask.rights());
                vec![]
            }
            _ => run(&mut t, request(&id)),
        };
        for order in orders {
            if let Order::Answer { id, .. } = order {
                assert!(answered.insert(id));
            }
        }
        if t.shown().phase == Phase::Asking {
            assert!(t.shown().asks().next().is_some());
        }
    }
}

#[test]
fn an_item_id_reused_by_a_new_turn_cannot_modify_the_previous_turn() {
    let mut t = Talk::new(Provider::Claude, Rights::default());
    for line in ["first", "second"] {
        t.say(line);
        run(&mut t, Event::Step(Step::new("a", shell(line))));
        run(&mut t, Event::End(EndOf::Done));
    }
    let steps = t
        .shown()
        .items
        .iter()
        .filter(|x| matches!(x, Item::Step(_)))
        .count();
    assert_eq!(steps, 2);
}
#[test]
fn a_sandbox_command_never_offers_always_even_if_the_request_names_another_row() {
    let mut t = Talk::new(Provider::Codex, Rights::default());
    t.say("start");
    run(
        &mut t,
        Event::Asks {
            id: "request".into(),
            reach: Reach::Command,
            what: shell("echo ok; sudo reboot"),
        },
    );
    assert!(
        !t.shown()
            .asks()
            .next()
            .unwrap()
            .choices
            .contains(&Choice::Always)
    );
}
#[test]
fn taking_control_stops_the_next_queued_turn_until_control_is_given_back() {
    let mut t = Talk::new(Provider::Claude, Rights::default());
    t.say("first");
    t.say("next");
    run(&mut t, Event::Turn);
    t.take();
    assert!(run(&mut t, Event::End(EndOf::Done)).is_empty());
    assert_eq!(t.shown().holder, Holder::Person);
    assert!(matches!(t.give().as_slice(),[Order::Say{text,..}] if text.contains("next")));
}

#[test]
fn giving_back_after_removing_the_last_waiting_message_finishes_the_turn() {
    let mut talk = Talk::new(Provider::Claude, Rights::default());
    talk.say("first");
    run(&mut talk, Event::Turn);
    talk.take();
    talk.say("queued");
    run(&mut talk, Event::End(EndOf::Done));
    talk.remove_waiting(0);
    assert!(talk.give().is_empty());
    assert_eq!(talk.shown().phase, Phase::Ended(EndOf::Done));
    assert_eq!(talk.shown().holder, Holder::Nobody);
}

#[test]
fn a_refused_steer_keeps_the_question_after_it_answerable() {
    let mut talk = Talk::new(Provider::Codex, Rights::default());
    talk.say("first");
    run(&mut talk, Event::Turn);
    talk.say("also this");
    talk.add(0);
    run(&mut talk, request("waiting"));
    run(&mut talk, Event::Deferred("also this".into()));
    assert_eq!(talk.shown().waiting, ["also this"]);
    assert_eq!(talk.answer("waiting", Choice::No).len(), 1);
}

#[test]
fn codex_prompts_for_the_same_programs_that_the_table_checks() {
    let rules = codex::rules(Preset::Approve.rights());
    for bin in [
        "sudo reboot",
        "/sbin/reboot",
        "sudo /usr/bin/docker",
        "/usr/sbin/nft",
        "telinit",
        "sudo ssh",
    ] {
        let words = bin
            .split(' ')
            .map(|s| format!("\"{s}\""))
            .collect::<Vec<_>>()
            .join(",");
        assert!(rules.contains(&format!("pattern=[{words}]")), "{bin}");
    }
}

#[test]
fn a_command_is_judged_before_it_is_shortened_for_display() {
    use serde_json::json;
    for n in [256 * 1024, 1024 * 1024] {
        let line = format!(
            "echo {}; {}",
            "a".repeat(n),
            if n == 256 * 1024 { "reboot" } else { "ls" }
        );
        let rights = Preset::All.rights();
        let mut d = claude::Claude::new("id".into(), rights);
        let hook = json!({"type":"control_request","request_id":"a","request":{"subtype":"hook_callback","input":{"tool_name":"Bash","tool_input":{"command":line}}}});
        assert_eq!(
            d.line(&hook).send[0]["response"]["response"]["hookSpecificOutput"]["permissionDecision"],
            "ask"
        );
        let mut d = codex::Codex::new(rights, ".", None);
        d.line(&json!({"method":"turn/started","params":{"turn":{"id":"new"}}}));
        let ask = json!({"id":12,"method":"item/commandExecution/requestApproval","params":{"turnId":"new","command":line}});
        let mut t = Talk::new(Provider::Codex, rights);
        t.say("start");
        assert!(run(&mut t, d.line(&ask).events.pop().unwrap()).is_empty());
        let open = t.shown().asks().next().unwrap();
        assert!(
            matches!(&open.what,What::Command{line:shown,..} if shown == &line || line.len() > 1024*1024 && shown.len() <= 1024*1024)
        );
        t.answer("12", Choice::No);
        assert!(t.shown().items.iter().any(|item| matches!(item,Item::Ask(Ask{what:What::Command{line,..},..}) if line.len()<=256*1024)));
    }
}

#[test]
fn always_allows_each_row_of_this_request_and_nothing_else() {
    let mut talk = Talk::new(Provider::Claude, Rights::default());
    talk.say("start");
    let ask = |id: &str| Event::Asks {
        id: id.into(),
        what: shell("curl x"),
        reach: Reach::Internet,
    };
    run(&mut talk, ask("first"));
    assert_eq!(
        talk.shown().asks().next().unwrap().always,
        [Reach::Internet, Reach::Command]
    );
    talk.answer("first", Choice::Always);
    let mut expected = Rights::default();
    expected[Reach::Command] = Rule::Allow;
    expected[Reach::Internet] = Rule::Allow;
    assert_eq!(talk.rights(), expected);
    assert!(matches!(
        run(&mut talk, ask("second")).as_slice(),
        [Order::Answer {
            choice: Choice::Once,
            ..
        }]
    ));
    run(
        &mut talk,
        Event::Asks {
            id: "shutdown".into(),
            what: shell("curl x; reboot"),
            reach: Reach::Command,
        },
    );
    assert!(
        !talk
            .shown()
            .asks()
            .next()
            .unwrap()
            .choices
            .contains(&Choice::Always)
    );
}

#[test]
fn a_final_block_replaces_its_own_draft_even_across_a_persons_message() {
    for provider in [Provider::Claude, Provider::Codex] {
        let mut t = Talk::new(provider, Rights::default());
        t.say("first");
        run(&mut t, Event::Turn);
        run(
            &mut t,
            Event::Text {
                id: "x".into(),
                add: "part".into(),
            },
        );
        t.say("next");
        t.add(0);
        run(
            &mut t,
            Event::Message {
                said: Said {
                    id: "x".into(),
                    text: "whole".into(),
                    cut: 0,
                },
                thought: false,
                replace: true,
            },
        );
        assert!(
            matches!(&t.shown().items[..],[_,Item::Agent(a),Item::Person(_)] if a.text=="whole")
        );
        run(&mut t, Event::End(EndOf::Done));
        assert!(
            matches!(run(&mut t,Event::Deferred("next".into())).as_slice(),[Order::Say{text,..}] if text=="next")
        );
    }
}

#[test]
fn taking_control_before_ready_keeps_the_first_text_until_give() {
    for provider in [Provider::Claude, Provider::Codex] {
        let mut t = Talk::new(provider, Rights::default());
        t.say("first");
        t.take();
        assert_eq!(t.shown().waiting, ["first"]);
        run(&mut t, Event::End(EndOf::Stopped));
        assert!(matches!(t.give().as_slice(),[Order::Say{text,..}] if text.contains("first")));
        assert!(t.shown().waiting.is_empty());
    }
}

#[test]
fn only_send_waiting_releases_messages_after_an_interruption() {
    for end in [EndOf::Stopped, EndOf::Failed("failure".into()), EndOf::Lost] {
        let mut t = Talk::new(Provider::Claude, Rights::default());
        t.say("first");
        t.say("waiting");
        run(&mut t, Event::End(end));
        assert!(t.shown().unsent);
        assert!(matches!(t.send_waiting().as_slice(),[Order::Say{text,..}] if text=="waiting"));
        assert!(!t.shown().unsent);
        assert!(t.send_waiting().is_empty());
    }
}

#[test]
fn objects_named_web_remain_distinct_on_the_container_page() {
    let objects = [
        "docker restart web",
        "docker image rm web",
        "podbag volume rm web",
        "podman network rm web",
        "docker container rm web",
    ];
    for (i, a) in objects[1..].iter().enumerate() {
        for b in &objects[i + 2..] {
            assert!(shell(a).touched() != shell(b).touched());
        }
    }
}
