//! The terminal, driven by keys and clicks without opening a terminal.

use std::sync::Arc;
use std::sync::mpsc::Sender;

use firecrab_desktop::host::{Action, Host, Keep, Network, Snapshot, Trouble, VmState};
use firecrab_desktop::mock::{Mock, vm};
use firecrab_desktop::session::{Jobs, Msg};
use firecrab_desktop::settings::{Settings, Store};
use firecrab_desktop::tui::{Effect, Tui};
use firecrab_desktop::words::Words;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyCode::*, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::style::Modifier;
use unicode_width::UnicodeWidthStr;

#[path = "tui/commands.rs"]
mod commands;
#[path = "tui/controls.rs"]
mod controls;
#[path = "tui/sandbox.rs"]
mod sandbox;

fn open(mock: Mock, store: Store, korean: bool) -> (Arc<Mock>, Tui) {
    let mock = Arc::new(mock);
    let app = Tui::new(
        mock.clone(),
        Jobs::Inline,
        store,
        if korean { Words::KO } else { Words::EN },
    );
    (mock, app)
}

// Background readings have no fixed place among the requested replies.
fn ordered(messages: Sender<Msg>) -> Arc<dyn Fn(Msg) + Send + Sync> {
    Arc::new(move |msg| {
        if !matches!(msg, Msg::ReducedMotion(_) | Msg::Usage(_)) {
            let _ = messages.send(msg);
        }
    })
}

fn sample(change: impl FnOnce(&mut Snapshot)) -> Mock {
    let mock = Mock::sample();
    let mut state = mock.state.lock().unwrap();
    let s = state.as_mut().unwrap();
    // The same paths on every system, also without a home folder.
    s.folders[0].folder = "~/work/hello".into();
    s.folders[1].folder = "~/work/shop-api".into();
    change(s);
    drop(state);
    mock
}

fn main_screen() -> (Arc<Mock>, Tui) {
    let (mock, mut app) = open(sample(|_| {}), Store::sample(), true);
    key(&mut app, Char('t'));
    (mock, app)
}

fn guide(korean: bool) -> Tui {
    let mock = sample(|s| s.vms.clear());
    open(mock, Store::memory(Settings::default()), korean).1
}

fn key(app: &mut Tui, code: KeyCode) -> Option<Effect> {
    use std::cell::Cell;
    use std::time::{Duration, Instant};
    thread_local! {
        static NOW: Cell<Instant> = Cell::new(Instant::now());
    }
    let now = NOW.get() + Duration::from_millis(750);
    NOW.set(now);
    app.event_at(Event::Key(code.into()), now)
}

fn keys(app: &mut Tui, codes: &[KeyCode]) {
    for code in codes {
        key(app, *code);
    }
}

fn click(app: &mut Tui, column: u16, row: u16) -> Effect {
    app.event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }))
    .unwrap()
}

fn draw(app: &mut Tui, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    terminal.backend().buffer().clone()
}

fn text(buf: &Buffer) -> String {
    let mut lines = Vec::new();
    for y in 0..buf.area.height {
        let mut line = String::new();
        let mut x = 0;
        while x < buf.area.width {
            let cell = buf[(x, y)].symbol();
            line.push_str(cell);
            x += cell.width().max(1) as u16;
        }
        lines.push(line.trim_end().to_owned());
    }
    lines.join("\n")
}

fn screen(app: &mut Tui) -> String {
    text(&draw(app, 80, 24))
}

fn expect(actual: String, expected: &str) {
    assert_eq!(actual.lines().count(), expected.lines().count());
    for (i, (one, two)) in actual.split('\n').zip(expected.split('\n')).enumerate() {
        assert_eq!(one, two, "line {}\n{actual}", i + 1);
    }
}

fn path(app: &mut Tui, text: &str) {
    keys(app, &[Char('f'), Home, Delete, Delete]);
    app.event(Event::Paste(text.into()));
}

#[test]
fn a_running_sandbox_shows_its_facts_and_folders() {
    let (_, mut app) = main_screen();

    expect(
        screen(&mut app),
        r"  › │ ● dev   ○ legacy   ● web-test                    n 새 샌드박스   ? 도움말
  / │  1 개요   2 컨테이너   3 이미지   4 리눅스 앱
  c │
  ▦ │         ▄▄▄▄ ▄██▄▖        dev  [ ●] 켜짐
 ⋮≡ │      ▗▟█▛▀▀▘▐████▌
  R │     ▝▀▀▘     ▀▀▛▀ ▄▖      리눅스    Ubuntu 26.04
  L │   ▄███▄          ▐█▙      CPU       4개      ▃▂▂▁▁▂▂▃▂▁▂             18%
  C │   █████           ██      메모리    4 GB     ████───────          1.4 GB
  A │    ▀▀▀           ▐█▛      디스크    16 GB    ████───────          6.2 GB
  I │     ▜█▙▖    ▗▄▟▄▖▀▛       네트워크  sandbox  172.31.240.10
  k │      ▝▜██▄▄ █████
  K │         ▀▀▀▘▝▜█▛▀
  … │
    │   Enter 터미널    a 네트워크   p 포트   e 수정   f 폴더 연결
    │  d 끄고 삭제…   C 주소 복사   Tab 다른 샌드박스
    │  연결된 폴더
    │    ~/work/hello                      최신 상태
    │    ~/work/shop-api                   ! 양쪽에서 고친 파일 2개
    │
    │
    │
    │───────────────────────────────────────────────────────────────────────────
    │  팁  폴더를 연결하면 양쪽에서 같은 파일을 편집합니다.
  m │      t 다음 팁   x 닫기   T 시작할 때 보기: 예",
    );
}

#[test]
fn the_actions_follow_the_chosen_folder() {
    let (_, mut app) = main_screen();
    keys(&mut app, &[Down, Down]);
    expect(
        screen(&mut app),
        r"  › │ ● dev   ○ legacy   ● web-test                    n 새 샌드박스   ? 도움말
  / │  1 개요   2 컨테이너   3 이미지   4 리눅스 앱
  c │
  ▦ │         ▄▄▄▄ ▄██▄▖        dev  [ ●] 켜짐
 ⋮≡ │      ▗▟█▛▀▀▘▐████▌
  R │     ▝▀▀▘     ▀▀▛▀ ▄▖      리눅스    Ubuntu 26.04
  L │   ▄███▄          ▐█▙      CPU       4개      ▃▂▂▁▁▂▂▃▂▁▂             18%
  C │   █████           ██      메모리    4 GB     ████───────          1.4 GB
  A │    ▀▀▀           ▐█▛      디스크    16 GB    ████───────          6.2 GB
  I │     ▜█▙▖    ▗▄▟▄▖▀▛       네트워크  sandbox  172.31.240.10
  k │      ▝▜██▄▄ █████
  K │         ▀▀▀▘▝▜█▛▀
  … │
    │   Enter 여기서 터미널    r 해결하기   d 연결 해제   Esc 뒤로
    │  Tab 다른 샌드박스
    │  연결된 폴더
    │    ~/work/hello                      최신 상태
    │  › ~/work/shop-api                   ! 양쪽에서 고친 파일 2개
    │
    │
    │
    │───────────────────────────────────────────────────────────────────────────
    │  팁  폴더를 연결하면 양쪽에서 같은 파일을 편집합니다.
  m │      t 다음 팁   x 닫기   T 시작할 때 보기: 예",
    );
}

#[test]
fn a_failure_stays_under_the_sandbox_that_is_off() {
    let (mock, mut app) = main_screen();
    *mock.failure.lock().unwrap() =
        Some("error: the sandbox did not start within 60 seconds".into());
    keys(&mut app, &[Tab, Char('2'), Char('s')]);
    expect(
        screen(&mut app),
        r"  › │ ● dev   ○ legacy   ● web-test                    n 새 샌드박스   ? 도움말
  / │  1 개요   2 컨테이너   3 이미지   4 리눅스 앱
  c │
  ▦ │        ▄▄████▄▄▄          legacy  [● ] 꺼짐
 ⋮≡ │      ▗█▛▀     ▝▜█▖
  R │     ▟▛    ▗▖    ▜▛        리눅스    Debian 13
  L │     █    ▐      ▐▌        CPU       4개
  C │     █    ▐      ▟▘        메모리    4 GB
  A │     █▖    ▀▄▄▄▞▀          디스크    16 GB    ───────────          304 MB
  I │     ▝█▖                   네트워크  sandbox
  k │      ▝▜▖
  K │        ▝▀▄
  … │
    │   Enter 켜고 터미널    a 네트워크   p 포트   e 수정   f 폴더 연결
    │  d 삭제   Tab 다른 샌드박스
    │  연결된 폴더
    │    이 컴퓨터의 폴더를 연결하면 샌드박스에서 같은 파일로 작업할 수
    │    있습니다.
    │
    │
────────────────────────────────────────────────────────────────────────────────
  ! legacy · 켜기 실패
  error: the sandbox did not start within 60 seconds
    아무 키나 누르면 닫힙니다.",
    );
}

#[test]
fn a_taken_name_is_marked_in_the_form() {
    let (_, mut app) = main_screen();
    keys(&mut app, &[Char('n'), Backspace, Backspace]);
    expect(
        screen(&mut app),
        r"  › │ ● dev   ○ legacy   ● web-test                    n 새 샌드박스   ? 도움말
  / │  1 개요   2 컨테이너   3 이미지   4 리눅스 앱
  c │
╭─ 새 샌드박스 ────────────────────────────────────────────────────────────────╮
│                                                                              │
│   이름      dev                                                              │
│             이미 있는 이름입니다.                                            │
│   › Ubuntu 26.04  있음                                                       │
│     Debian 13  있음                                                          │
│     Fedora  내려받기                                                         │
│     Alpine  내려받기                                                         │
│     Rocky Linux  내려받기                                                    │
│     AlmaLinux  내려받기  시험 안 됨                                          │
│     openSUSE Leap  내려받기                                                  │
│     더 찾기 ›                                                                │
│   크기      [작게]        [보통]        [크게]        [아주 크게]            │
│             1 CPU · 2 GB  2 CPU · 4 GB  4 CPU · 8 GB  8 CPU · 16 GB          │
│   옵션      ‹ ▾ ›                                                            │
│                                                                              │
│    Enter 만들고 켜기    ↑↓ 이동   ←→ 바꾸기   Esc 취소                       │
╰──────────────────────────────────────────────────────────────────────────────╯
    │
    │
  m │",
    );
}

#[test]
fn a_folder_can_be_completed_from_the_list() {
    let (_, mut app) = main_screen();
    path(&mut app, "~/work/");
    app.inside(
        "~/work/",
        ["api", "hello", "shop-api", "site", "tools", "web", "z"]
            .map(|name| format!("~/work/{name}/"))
            .to_vec(),
    );
    expect(
        screen(&mut app),
        r"  › │ ● dev   ○ legacy   ● web-test                    n 새 샌드박스   ? 도움말
  / │  1 개요   2 컨테이너   3 이미지   4 리눅스 앱
  c │
  ▦ │         ▄▄▄▄ ▄██▄▖        dev  [ ●] 켜짐
 ⋮≡ │      ▗▟█▛▀▀▘▐████▌
  R │   ╭─ 연결할 폴더 ────────────────────────────────────────────────╮
  L │   │                                                              │
  C │   │   ~/work/                                                    │
  A │   │                                                              │
  I │   │   ~/work/api/                                                │
  k │   │   ~/work/hello/                                              │
  K │   │   ~/work/shop-api/                                           │
  … │   │   ~/work/site/                                               │
    │   │   ~/work/tools/                                              │
    │   │   2개 더 있습니다                                            │
    │   │                                                              │
    │   │                                                              │
    │   │    Enter 다음    Tab 이어 쓰기   ↑↓ 고르기   Esc 취소        │
    │   ╰──────────────────────────────────────────────────────────────╯
    │
    │
    │
    │
  m │",
    );
}

#[test]
fn the_connection_question_shows_all_three_warnings() {
    let (_, mut app) = main_screen();
    path(&mut app, "~/work/new project");
    key(&mut app, Enter);
    app.checked("~/work/new project", Some("~/work/new project".into()));
    expect(
        screen(&mut app),
        r"  › │ ● dev   ○ legacy   ● web-test                    n 새 샌드박스   ? 도움말
  / │  1 개요   2 컨테이너   3 이미지   4 리눅스 앱
  c │
  ▦ │   ╭─ dev에 이 폴더를 연결할까요? ────────────────────────────────╮
 ⋮≡ │   │                                                              │
  R │   │   ~/work/new project                                         │
  L │   │                                                              │
  C │   │   수정과 삭제가 양쪽에 모두 반영됩니다. 앱을 닫아도          │
  A │   │   계속됩니다.                                                │
  I │   │                                                              │
  k │   │   샌드박스의 프로그램이 이 폴더의 파일을 읽고 바꿀 수        │
  K │   │   있습니다. 비밀번호나 키 파일은 폴더 밖으로 옮기세요.       │
  … │   │                                                              │
    │   │   폴더를 통째로 바꾸거나 백업에서 복원하기 전에는 연결을     │
    │   │   해제하세요. 반대쪽 파일이 삭제될 수 있습니다.              │
    │   │                                                              │
    │   │                                                              │
    │   │    Enter 연결    Esc 취소                                    │
    │   │                                                              │
    │   ╰──────────────────────────────────────────────────────────────╯
    │
    │
    │
  m │",
    );
}

#[test]
fn the_delete_question_highlights_cancel() {
    let (_, mut app) = main_screen();
    keys(&mut app, &[Tab, Char('2'), Char('d')]);
    expect(
        screen(&mut app),
        r"  › │ ● dev   ○ legacy   ● web-test                    n 새 샌드박스   ? 도움말
  / │  1 개요   2 컨테이너   3 이미지   4 리눅스 앱
  c │
  ▦ │        ▄▄████▄▄▄          legacy  [● ] 꺼짐
 ⋮≡ │      ▗█▛▀     ▝▜█▖
  R │     ▟▛    ▗▖    ▜▛        리눅스    Debian 13
  L │     █    ▐      ▐▌        CPU       4개
  C │     ╭─ legacy 샌드박스를 삭제할까요? ──────────────────────────╮
  A │     │                                                          │
  I │     │   샌드박스와 그 디스크를 삭제합니다. 되돌릴 수 없습니다. │
  k │     │   연결된 폴더의 파일은 이 컴퓨터에 남습니다.             │
  K │     │                                                          │
  … │     │                                                          │
    │     │   y 삭제    Esc 취소                                     │
    │     │                                                          │
    │     ╰──────────────────────────────────────────────────────────╯
    │
    │
    │
    │
    │
    │
    │
  m │",
    );
}

#[test]
fn the_conflict_question_says_where_the_other_file_goes() {
    let (_, mut app) = main_screen();
    keys(&mut app, &[End, Char('r')]);
    expect(
        screen(&mut app),
        r"  › │ ● dev   ○ legacy   ● web-test                    n 새 샌드박스   ? 도움말
  / │  1 개요   2 컨테이너   3 이미지   4 리눅스 앱
  c │
  ▦ │         ▄▄▄▄ ▄██▄▖        dev  [ ●] 켜짐
 ⋮≡ │      ▗▟█▛▀▀▘▐████▌
  R │   ╭─ 어느 파일을 남길까요? ──────────────────────────────────────╮
  L │   │                                                              │
  C │   │   config.toml                                                │
  A │   │   양쪽에서 모두 고친 파일입니다. 남은 파일은 2개입니다.      │
  I │   │                                                              │
  k │   │   › 이 컴퓨터의 파일                                         │
  K │   │     샌드박스의 파일                                          │
  … │   │                                                              │
    │   │   샌드박스의 파일은 샌드박스 안 보관 폴더                    │
    │   │   (~/.local/share/firecrab/replaced)로 옮깁니다.             │
    │   │                                                              │
    │   │                                                              │
    │   │    Enter 이 파일 남기기    ↑↓ 고르기   Esc 취소              │
    │   ╰──────────────────────────────────────────────────────────────╯
    │
    │
    │
    │
  m │",
    );
}

#[test]
fn help_lists_the_keys() {
    let (_, mut app) = main_screen();
    key(&mut app, Char('?'));
    expect(
        screen(&mut app),
        r"  › │ ●╭─ 도움말 ───────────────────────────────────────────────────────╮도움말
  / │  │   Ctrl+Tab     다른 샌드박스                                   │
  c │  │   Tab          사이드바와 페이지 사이를 이동합니다.            │
  ▦ │  │   Space  .     샌드박스 메뉴                                   │
 ⋮≡ │  │   b  <  >      사이드바 너비 조절                              │
  R │  │   A            모든 샌드박스                                   │
  L │  │   F9  ← →      CPU 사용 기록                                   │
  C │  │   1–4          섹션 선택                                       │
  A │  │   m            메뉴                                            │
  I │  │   ↑ ↓          폴더 고르기                                     │
  k │  │   Enter        터미널 열기                                     │
  K │  │   s            켜기, 끄기                                      │
  … │  │   n            새 샌드박스                                     │
    │  │   f            폴더 연결                                       │
    │  │   r            양쪽에서 고친 파일 해결                         │
    │  │   d            샌드박스 삭제, 폴더 연결 해제                   │
    │  │   c            대화                                            │
    │  │   C            주소 복사                                       │
    │  │   0            작업                                            │
    │  │   @            한눈에 보기                                     │
    │  │   R            컨트롤 범위                                     │
    │  │   L            AI 계정                                         ↓
    │  │    Esc 닫기    : 모든 명령                                     │
  m │  ╰────────────────────────────────────────────────────────────────╯",
    );
    key(&mut app, End);
    let rest = screen(&mut app);
    for line in [
        "g            처음 안내 보기",
        "v            그림 방식",
        "i            아이콘 바꾸기",
        "? i          언어",
        "q  Ctrl+C    끝내기. 샌드박스는 그대로 켜져 있습니다.",
    ] {
        assert!(rest.contains(line), "{line}");
    }
}

fn expect_crab(actual: String, expected: &str) {
    if std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()) {
        return expect(actual, expected);
    }
    let plain = [
        "    ███▄▄██",
        "   ███████▀    ██",
        "    ██████ ▄███████▄▄    ▄▄",
        "     ▀██▀ ████ ██ ████ ▄███ ▄",
        "      ▀▀████████████████████▀",
        "        ███████████████▀██▀",
        "     ▄█▀ ▀███████████▀▄▄",
        "       ▄█▀   ▀▀▀▀  ▀█  ▀▀",
    ];
    let mut lines: Vec<_> = expected.split('\n').map(str::to_owned).collect();
    for (line, art) in lines[6..].iter_mut().zip(plain) {
        let start = if line.contains('│') { 5 } else { 0 };
        let left = line.chars().take(start).collect::<String>();
        *line = format!(
            "{left}{art}{}",
            line.chars().skip(start + art.width()).collect::<String>()
        );
    }
    expect(actual, &lines.join("\n"));
}

#[test]
fn a_service_that_is_off_can_be_started() {
    let (_, mut app) = open(Mock::new(Err(Trouble::ServiceOff)), Store::sample(), true);

    expect_crab(
        screen(&mut app),
        r"  › │ Firecrab                                                         ? 도움말
  / │───────────────────────────────────────────────────────────────────────────
  c │
 ⋮≡ │
  R │
  L │     ▄▄
  C │    ▀▀▀▄▄▀▀
  A │   ▀▀▀▀▀▀▀▀    ▀▀             Firecrab 서비스가 꺼져 있습니다
  I │    ▀▀▀▀▀▀ ▄▀▀▀▀▀▀▀▄▄    ▄▄
  k │     ▀▀▀▀ ▀▀▀▀▀▀▀▀▀▀▀▀ ▄▀▀▀ ▄ 샌드박스를 사용하려면 서비스를 시작하세요.
  K │      ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀ 몇 분 걸릴 수 있습니다.
  … │        ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
    │     ▄▀▀ ▀▀▀▀▀▀▀▀▀▀▀▀▀▄▄
    │       ▄▀▀   ▀▀▀▀  ▀▀  ▀▀      Enter 서비스 시작    q 끝내기
    │
    │
    │
    │
    │
    │
    │
    │
    │
  m │",
    );
}

#[test]
fn a_narrow_screen_leaves_out_the_logo() {
    let (_, mut app) = main_screen();
    keys(&mut app, &[Char('t'), Char('t'), Char('t')]);
    expect(
        text(&draw(&mut app, 50, 20)),
        r" ● dev   ○ legacy   ● web-test               n  ?
  개요 컨테이너 이미지 리눅스 앱

  dev  [ ●] 켜짐
  리눅스    Ubuntu 26.04
  CPU       4개      ▃▂▂▁▁▂▂▃▂▁▂             18%
  메모리    4 GB     ████───────          1.4 GB
  디스크    16 GB    ████───────          6.2 GB
  네트워크  sandbox  172.31.240.10

   Enter 터미널    a 네트워크   p 포트   e 수정
  f 폴더 연결   d 끄고 삭제…   C 주소 복사
  Tab 다른 샌드박스
  연결된 폴더
    ~/work/hello        최신 상태
    ~/work/shop-api     ! 양쪽에서 고친 파일 2개

──────────────────────────────────────────────────
  팁  C를 누르면 주소를 복사합니다.
      t 다음 팁   x 닫기",
    );
}

#[test]
fn the_first_start_offers_a_tour() {
    let mut app = guide(true);

    expect_crab(
        screen(&mut app),
        r" Firecrab
────────────────────────────────────────────────────────────────────────────────



     ▄▄
    ▀▀▀▄▄▀▀
   ▀▀▀▀▀▀▀▀    ▀▀             Firecrab에 오신 것을 환영합니다
    ▀▀▀▀▀▀ ▄▀▀▀▀▀▀▀▄▄    ▄▄
     ▀▀▀▀ ▀▀▀▀▀▀▀▀▀▀▀▀ ▄▀▀▀ ▄ 이 컴퓨터에서 리눅스를 바로 사용하는 앱입니다.
      ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀ 짧은 안내를 보시겠어요?
        ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀
     ▄▀▀ ▀▀▀▀▀▀▀▀▀▀▀▀▀▄▄
       ▄▀▀   ▀▀▀▀  ▀▀  ▀▀      Enter 안내 보기    Esc 건너뛰기   i 언어









",
    );
}

#[test]
fn the_first_step_explains_the_tabs() {
    let mut app = guide(true);
    key(&mut app, Enter);
    expect(
        screen(&mut app),
        r" Firecrab                                                                 1 / 3
────────────────────────────────────────────────────────────────────────────────


    샌드박스 선택

    샌드박스는 이 컴퓨터와 분리된 작은 리눅스입니다.
    탭에서 켜고 끄고, 터미널을 열고, 폴더를 연결합니다.



     ● dev   ○ legacy   ● web-test
    ━━━━━━━─────────────────────────────

     ● 켜진 샌드박스
     ○ 꺼진 샌드박스




     Enter 다음    ← 뒤로   Esc 건너뛰기


",
    );
}

#[test]
fn a_first_sandbox_gets_a_choice_of_sizes() {
    let mut app = guide(true);
    keys(&mut app, &[Enter, Enter]);
    expect(
        screen(&mut app),
        r" Firecrab                                                                 2 / 3
────────────────────────────────────────────────────────────────────────────────


    첫 샌드박스의 크기를 고르세요

    만들기 전에 이름과 크기를 다시 바꿀 수 있습니다.


      작게        명령과 간단한 시험
                  CPU 1개, 메모리 2 GB, 디스크 8 GB

    › 보통        대부분의 개발 (추천)
                  CPU 2개, 메모리 4 GB, 디스크 16 GB

      크게        큰 빌드와 여러 프로그램
                  CPU 4개, 메모리 8 GB, 디스크 32 GB



     Enter 다음    ↑↓ 고르기   ← 뒤로   Esc 건너뛰기


",
    );
}

#[test]
fn the_last_step_explains_each_way_to_open_the_sandboxes() {
    let mut app = guide(true);
    keys(&mut app, &[Enter, Enter, Enter]);
    expect(
        screen(&mut app),
        r" Firecrab                                                                 3 / 3
────────────────────────────────────────────────────────────────────────────────


    창, 터미널, 브라우저에서 엽니다

    세 곳 모두 같은 샌드박스를 보여 줍니다. 브라우저는 w로 엽니다.


      창          Firecrab Desktop

      터미널      지금 여기

      브라우저    w


    [x] 시작할 때 팁 보기   Space 바꾸기



     Enter 샌드박스 만들기    ← 뒤로   Esc 건너뛰기


",
    );
}

#[test]
fn enter_opens_the_chosen_folder_in_this_terminal() {
    let (_, mut app) = main_screen();
    key(&mut app, Down);
    assert_eq!(
        key(&mut app, Enter),
        Some(Effect::Shell {
            vm: "1".into(),
            name: "dev".into(),
            folder: Some("~/work/hello".into()),
        })
    );
    assert_eq!(key(&mut app, Enter), None, "one shell at a time");
}

#[test]
fn a_sandbox_that_is_off_can_be_opened_or_just_started() {
    let (mock, mut app) = main_screen();
    keys(&mut app, &[Tab, Char('2'), Char('S'), Char('ㄴ')]);
    assert_eq!(
        mock.asked(),
        [Action::Start("2".into()), Action::Stop("2".into())]
    );
    assert_eq!(
        key(&mut app, Enter),
        Some(Effect::Shell {
            vm: "2".into(),
            name: "legacy".into(),
            folder: None,
        })
    );
}

#[test]
fn a_service_mismatch_offers_the_update_page_in_the_terminal() {
    let (mock, mut app) = open(Mock::basic(), Store::sample(), false);
    *mock.failure.lock().unwrap() = Some("The Firecrab service is older than this command.".into());
    keys(&mut app, &[Tab, Char('2'), Char('s')]);
    let page = screen(&mut app);
    assert!(page.contains(Words::EN.t("guest.needs_update")));
    assert!(page.contains("u Updates"));
    key(&mut app, Char('u'));
    assert!(mock.update_reads.load(std::sync::atomic::Ordering::Relaxed) > 0);
}

#[test]
fn folder_support_controls_the_terminal_and_its_help() {
    for folder in [false, true] {
        let (_, mut app) = open(
            sample(|s| s.abilities.folder = folder),
            Store::sample(),
            false,
        );
        keys(&mut app, &[Tab, Char('1')]);
        let page = screen(&mut app);
        assert_eq!(page.contains("Connected folders"), folder);
        key(&mut app, Char('?'));
        let help = screen(&mut app);
        assert_eq!(help.contains("Connect a folder"), folder);
        assert_eq!(help.contains("disconnect a folder"), folder);
    }
}

#[test]
fn an_older_command_offers_both_start_and_terminal_but_no_folders() {
    let (mock, mut app) = open(Mock::basic(), Store::sample(), false);
    keys(&mut app, &[Tab, Char('2')]);
    let before = screen(&mut app);
    assert!(!before.contains("cannot connect folders"));
    assert!(!before.contains("Connected folders"));
    assert!(!before.contains("f Connect"));
    assert!(before.contains("[● ] Off") && before.contains("Enter Start and open"));
    keys(&mut app, &[Char('f'), Char('s')]);
    assert_eq!(mock.asked(), [Action::Start("2".into())]);
    key(&mut app, Char('s'));
    assert!(matches!(key(&mut app, Enter), Some(Effect::Shell {vm, ..}) if vm == "2"));
}

#[test]
fn only_the_sandbox_opening_a_terminal_is_marked_as_starting() {
    let mock = sample(|s| {
        s.abilities.shell = false;
        s.vms[0].state = VmState::Stopped;
    });
    let (_, mut app) = open(mock, Store::sample(), false);
    keys(&mut app, &[Tab, Char('2')]);
    assert!(matches!(key(&mut app, Enter), Some(Effect::Shell {vm, ..}) if vm == "2"));
    let starting = screen(&mut app);
    assert!(starting.contains("Turning on") && starting.contains("Starting"));
    assert!(!starting.contains("legacy  [● ] Off"));
    keys(&mut app, &[Tab, Char('1')]);
    let other = screen(&mut app);
    assert!(other.contains("dev  [● ] Off"));
    assert!(!other.contains("Turning on"));
}

#[test]
fn the_initial_network_leaves_the_default_to_the_command() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    keys(&mut app, &[Char('n'), Enter]);
    let [Action::Create(new)] = &mock.asked()[..] else {
        panic!()
    };
    assert_eq!(new.network, None);
}

#[test]
fn the_sample_mark_stays_on_the_top_line_of_a_narrow_terminal() {
    for (korean, sample) in [(true, "예시"), (false, "Sample")] {
        let (_, mut app) = open(Mock::interactive(), Store::sample(), korean);
        for keycode in [Right, Char('n'), Esc, Char(':')] {
            key(&mut app, keycode);
            let page = text(&draw(&mut app, 40, 12));
            assert!(page.lines().next().unwrap().contains(sample), "{page}");
        }
    }
}

#[test]
fn new_and_pictures_fit_a_narrow_terminal() {
    for korean in [false, true] {
        let (_, mut app) = open(Mock::sample(), Store::sample(), korean);
        for (shortcut, title) in [
            ('n', if korean { "샌드박스" } else { "sandbox" }),
            ('v', if korean { "그림 방식" } else { "Pictures" }),
        ] {
            key(&mut app, Char(shortcut));
            let page = text(&draw(&mut app, 40, 12));
            assert!(page.contains(title), "{page}");
            key(&mut app, Esc);
        }
    }
}

#[test]
fn an_image_can_be_downloaded_and_the_network_chosen() {
    let mock = Mock::basic();
    mock.choices.lock().unwrap().images.clear();
    mock.choices.lock().unwrap().networks.push(Network {
        id: "n2".into(),
        name: "office".into(),
    });
    let (mock, mut app) = open(mock, Store::sample(), false);
    keys(&mut app, &[Char('n'), Down, Right, Down, Right, Enter]);
    let [Action::Create(new)] = &mock.asked()[..] else {
        panic!()
    };
    assert_eq!(
        new.image,
        Some(firecrab_desktop::host::SandboxImage::Download(
            "Debian",
            "debian:latest"
        ))
    );
    assert_eq!(new.network.as_deref(), Some("n2"));
}

#[test]
fn a_disk_must_fit_the_image() {
    let mock = Mock::basic();
    mock.choices.lock().unwrap().images[0].min_disk_gb = 32;
    let (mock, mut app) = open(mock, Store::sample(), false);
    keys(&mut app, &[Char('N'), Enter]);
    assert!(mock.asked().is_empty());
    assert!(screen(&mut app).contains("32 GB"));
    keys(
        &mut app,
        &[
            BackTab,
            Right,
            Tab,
            Tab,
            Tab,
            Backspace,
            Backspace,
            Char('3'),
            Char('2'),
            Enter,
        ],
    );
    assert!(matches!(&mock.asked()[0], Action::Create(new) if new.disk_gb == 32));
}

#[test]
fn the_form_opens_with_the_size_chosen_in_the_guide() {
    let mut app = guide(false);
    keys(&mut app, &[Enter, Enter, Down, Enter, Char(' '), Enter]);
    keys(&mut app, &[BackTab, Right]);
    let form = screen(&mut app);
    for item in ["New sandbox", "4 CPU · 8 GB", "−    4", "−    8", "−    32"] {
        assert!(form.contains(item), "{form}");
    }
}

#[test]
fn the_first_key_after_a_failure_only_closes_the_message() {
    let (mock, mut app) = main_screen();
    *mock.failure.lock().unwrap() = Some("not enough space".into());
    key(&mut app, Char('s'));
    assert!(screen(&mut app).contains("! dev · 끄기 실패\n  not enough space"));
    assert_eq!(key(&mut app, Char('q')), Some(Effect::Redraw));
    assert!(!screen(&mut app).contains("not enough space"));
    assert_eq!(key(&mut app, Char('ㅂ')), Some(Effect::Quit));
}

#[test]
fn deletion_needs_y_and_never_enter() {
    let (mock, mut app) = main_screen();
    keys(&mut app, &[Tab, Char('2'), Char('ㅇ'), Enter]);
    assert!(mock.asked().is_empty());
    key(&mut app, Char('ㅛ'));
    assert!(mock.asked().is_empty());
    key(&mut app, Char('y'));
    assert_eq!(mock.asked(), [Action::Delete("2".into())]);
    assert!(!screen(&mut app).contains("legacy"));
}

#[test]
fn a_question_is_closed_if_its_sandbox_disappears() {
    let (mock, mut app) = main_screen();
    keys(&mut app, &[Tab, Char('2'), Char('d')]);
    let mut s = mock.snapshot().unwrap();
    s.vms.remove(1);
    app.apply(Msg::Snapshot(Ok(s)));
    key(&mut app, Char('y'));
    assert!(mock.asked().is_empty());
    assert!(screen(&mut app).contains("Ubuntu"));
}

#[test]
fn clicks_choose_tabs_folders_actions_and_answers() {
    let (mock, mut app) = main_screen();
    screen(&mut app);
    click(&mut app, 17, 0);
    assert!(screen(&mut app).contains("Debian"));
    click(&mut app, 9, 0);
    screen(&mut app);
    click(&mut app, 14, 17);
    assert!(
        draw(&mut app, 80, 24)[(9, 17)]
            .modifier
            .contains(Modifier::REVERSED)
    );
    click(&mut app, 34, 13);
    assert!(screen(&mut app).contains("config.toml"));
    click(&mut app, 18, 11);
    click(&mut app, 16, 17);
    let root = std::path::Path::new("~/work/shop-api");
    assert_eq!(
        mock.asked(),
        [Action::Resolve {
            vm: "1".into(),
            file: root.join("config.toml"),
            keep: Keep::Sandbox
        }]
    );
    assert!(screen(&mut app).contains("src/main.rs"));
    key(&mut app, Enter);
    assert!(!screen(&mut app).contains("어느 파일"));
    key(&mut app, Char('d'));
    assert_eq!(
        mock.asked()[2],
        Action::Disconnect {
            vm: "1".into(),
            folder: root.into()
        }
    );
}

#[test]
fn shortcuts_leave_text_alone_and_control_c_always_exits() {
    let (_, mut app) = main_screen();
    key(&mut app, Char('ㅜ'));
    keys(
        &mut app,
        &[Home, Char('ㅎ'), End, Char('q'), Char('j'), Char('ㅅ')],
    );
    assert!(screen(&mut app).contains("ㅎdev-2qjㅅ"));
    let ctrl = KeyEvent::new(Char('c'), KeyModifiers::CONTROL);
    assert_eq!(app.event(Event::Key(ctrl)), Some(Effect::Quit));
}

#[test]
fn only_a_directory_can_proceed_to_confirmation() {
    let (mock, mut app) = main_screen();
    path(&mut app, "~/work/");
    app.inside("~/work/", vec!["~/work/one/".into(), "~/work/two/".into()]);
    key(&mut app, Down);
    assert_eq!(
        key(&mut app, Tab),
        Some(Effect::Inside("~/work/two/".into()))
    );
    app.checked("~/work/", Some("stale".into()));
    assert_eq!(
        key(&mut app, Enter),
        Some(Effect::Check("~/work/two/".into()))
    );
    app.checked("~/work/two/", None);
    assert!(screen(&mut app).contains("폴더가 아닙니다."));
    app.checked("~/work/two/", Some("two".into()));
    assert!(mock.asked().is_empty());
    key(&mut app, Enter);
    assert_eq!(
        mock.asked(),
        [Action::Connect {
            vm: "1".into(),
            folder: "two".into()
        }]
    );
}

#[test]
fn a_long_tab_row_follows_the_chosen_tab() {
    let mock = sample(|s| {
        for i in 4..=26 {
            s.vms.push(vm(
                &i.to_string(),
                &format!("test-{i}"),
                "alpine",
                VmState::Stopped,
            ));
        }
    });
    let (_, mut app) = open(mock, Store::sample(), false);
    assert!(screen(&mut app).lines().next().unwrap().contains('›'));
    app.event(Event::Key(KeyEvent::new(BackTab, KeyModifiers::CONTROL)));
    let last = screen(&mut app);
    let header = last.lines().next().unwrap();
    assert!(header.contains('‹') && header.contains("test-26"));
    keys(&mut app, &[Tab, Char('9')]);
    let middle = screen(&mut app);
    let header = middle.lines().next().unwrap();
    assert!(header.contains('‹') && header.contains('›') && header.contains("test-9"));
}

#[test]
fn the_end_of_a_long_path_and_its_problem_stay_visible() {
    let mock = sample(|s| {
        for i in 0..30 {
            let mut row = s.folders[0].clone();
            row.folder = format!("/work/{}/project-{i}", "long/".repeat(18)).into();
            row.state = "blocked".into();
            row.text =
                "A long explanation of a problem with this folder. Disconnect it and try again."
                    .into();
            s.folders.push(row);
        }
    });
    let (_, mut app) = open(mock, Store::sample(), false);
    key(&mut app, End);
    let last = screen(&mut app);
    assert!(last.contains('…') && last.contains("project-29"));
    assert!(last.contains("Disconnect") && last.contains("try again."));
    key(&mut app, Home);
    assert!(screen(&mut app).contains("› ~/work/hello"));
}

#[test]
fn a_moving_sandbox_has_no_power_or_shell_action() {
    let mock = sample(|s| s.vms[0].state = VmState::Stopping);
    let (mock, mut app) = open(mock, Store::sample(), false);
    keys(&mut app, &[Tab, Char('1')]);
    let shown = screen(&mut app);
    assert!(shown.contains("Stopping") && !shown.contains("Enter Terminal"));
    keys(&mut app, &[Char('s'), Char('d')]);
    assert_eq!(key(&mut app, Enter), None);
    assert_eq!(
        app.event(Event::Key(KeyEvent::new(Char('ㅊ'), KeyModifiers::SHIFT))),
        Some(Effect::Copy("172.31.240.10".into()))
    );
    assert_eq!(key(&mut app, Char('ㅈ')), Some(Effect::Browser));
    assert!(mock.asked().is_empty());
}

#[test]
fn tips_can_be_closed_reopened_and_changed_by_click_or_key() {
    let (_, mut app) = main_screen();
    let first = screen(&mut app);
    click(&mut app, 12, 23);
    assert_ne!(screen(&mut app), first);
    click(&mut app, 23, 23);
    assert!(!screen(&mut app).contains("다음 팁"));
    keys(&mut app, &[Char('t'), Char('ㅆ')]);
    assert!(screen(&mut app).contains("보기: 아니요"));
    app.event(Event::Key(KeyEvent::new(Char('t'), KeyModifiers::SHIFT)));
    assert!(screen(&mut app).contains("보기: 예"));
}

#[test]
fn both_languages_fit_from_one_cell_to_a_large_terminal() {
    for korean in [false, true] {
        let (_, mut app) = open(sample(|_| {}), Store::sample(), korean);
        let large = text(&draw(&mut app, 120, 40));
        assert!(large.contains("Ubuntu") && large.contains("172.31.240.10"));
        let tiny = text(&draw(&mut app, 39, 11));
        assert_eq!(tiny.lines().filter(|l| !l.is_empty()).count(), 1);
        assert!(tiny.contains(if korean { "터미널" } else { "terminal" }));
        for codes in [
            &[][..],
            &[Char('n')],
            &[Esc, Char('?')],
            &[Esc, End, Char('r')],
            &[Esc, Esc, Char('f')],
        ] {
            draw(&mut app, 80, 24);
            keys(&mut app, codes);
            for (width, height) in [
                (1, 1),
                (1, 24),
                (80, 1),
                (39, 11),
                (40, 12),
                (50, 20),
                (63, 19),
                (64, 20),
                (80, 24),
                (120, 40),
            ] {
                let buf = draw(&mut app, width, height);
                assert!(text(&buf).lines().all(|row| row.width() <= width as usize));
            }
        }
    }
}

#[test]
fn a_narrow_list_keeps_the_last_whole_folder_name() {
    let (_, mut app) = open(sample(|_| {}), Store::sample(), false);
    let actual = text(&draw(&mut app, 50, 20));
    assert!(
        actual.contains("~/work/shop-api    ! 2 files changed on bot…"),
        "{actual}"
    );
    key(&mut app, End);
    let chosen = text(&draw(&mut app, 50, 20));
    assert!(chosen.contains("…/shop-api"), "{chosen}");
    assert!(chosen.contains("! 2 files changed on both sides"));
}

#[test]
fn tips_also_follow_the_guide_when_there_are_no_sandboxes() {
    let mut app = guide(false);
    key(&mut app, Esc);
    assert!(screen(&mut app).contains("Next tip"));
    key(&mut app, Char('x'));
    assert!(!screen(&mut app).contains("Next tip"));
}

#[test]
fn an_unreadable_snapshot_cannot_leave_an_invisible_delete_question() {
    let (mock, mut app) = main_screen();
    keys(&mut app, &[Tab, Char('2'), Char('d')]);
    app.apply(Msg::Snapshot(Err(Trouble::ServiceOff)));
    assert!(screen(&mut app).contains("서비스 시작"));
    key(&mut app, Char('y'));
    assert!(mock.asked().is_empty());
}

#[test]
fn a_small_screen_keeps_the_address_when_a_message_arrives() {
    let (mock, mut app) = main_screen();
    *mock.failure.lock().unwrap() = Some("failed".into());
    key(&mut app, Char('s'));
    let small = text(&draw(&mut app, 40, 12));
    assert!(
        small.contains("네트워크  sandbox  172.31.240.10"),
        "{small}"
    );
}

#[test]
fn a_folder_problem_keeps_the_spacing_from_the_command() {
    let (mock, mut app) = main_screen();
    *mock.failure.lock().unwrap() = Some("bad path: /work/my  files".into());
    key(&mut app, Char('s'));
    assert!(screen(&mut app).contains("bad path: /work/my  files"));
}

#[test]
fn the_last_warning_can_be_read_even_in_a_small_dialog() {
    let (_, mut app) = open(sample(|_| {}), Store::sample(), false);
    keys(&mut app, &[End, Char('r')]);
    draw(&mut app, 40, 12);
    key(&mut app, PageDown);
    let after = text(&draw(&mut app, 40, 12));
    assert!(after.contains("the sandbox."), "{after}");
}

#[test]
fn the_full_state_fits_at_forty_columns() {
    let (_, mut app) = open(sample(|_| {}), Store::sample(), false);
    key(&mut app, End);
    let actual = text(&draw(&mut app, 40, 12));
    assert!(
        actual.contains("! 2 files changed on both sides"),
        "{actual}"
    );
}

#[test]
fn a_success_does_not_cover_the_buttons_of_a_new_dialog() {
    let (_, mut app) = main_screen();
    keys(&mut app, &[Down, Char('d'), Char('n')]);
    let actual = text(&draw(&mut app, 40, 12));
    assert!(actual.contains("Esc 취소"), "{actual}");
}

#[test]
fn the_busy_state_and_the_name_of_a_new_sandbox_come_from_the_session() {
    let mock = Arc::new(sample(|_| {}));
    let (tx, rx) = std::sync::mpsc::channel();
    let (refresh, _) = std::sync::mpsc::channel();
    let mut app = Tui::new(
        mock.clone(),
        Jobs::Threads {
            send: ordered(tx),
            refresh,
        },
        Store::sample(),
        Words::EN,
    );
    app.apply(Msg::Snapshot(mock.snapshot()));
    app.apply(rx.recv().unwrap());
    key(&mut app, Char('s'));
    let stopping = screen(&mut app);
    assert!(stopping.contains("Stopping"));
    assert!(!stopping.contains("Enter Terminal"));
    assert!(stopping.contains("f Connect") && stopping.contains("C Copy"));
    app.apply(rx.recv().unwrap());
    app.apply(Msg::Snapshot(mock.snapshot()));
    key(&mut app, Char('n'));
    app.apply(rx.recv().unwrap());
    key(&mut app, Enter);
    assert!(screen(&mut app).contains("Creating dev-2"));
    app.apply(rx.recv().unwrap());
    app.apply(Msg::Snapshot(mock.snapshot()));
    assert!(screen(&mut app).contains("dev-2  [ ●] On"));
}

#[test]
fn the_screen_stays_still_on_a_spare_key_or_an_unchanged_snapshot() {
    let (mock, mut app) = main_screen();
    assert!(!app.apply(Msg::Snapshot(mock.snapshot())));
    assert_eq!(
        app.event(Event::Key(KeyEvent::new(Char('z'), KeyModifiers::NONE))),
        None
    );
}

#[test]
fn a_long_problem_leaves_room_for_each_folder() {
    let mock = sample(|s| {
        for (i, row) in s.folders.iter_mut().enumerate() {
            row.folder = format!("/work/{}/project-{i}", "long/".repeat(18)).into();
            row.conflicts.clear();
            row.state = "blocked".into();
            row.text =
                "The folder is on a network drive that the sandbox cannot reach. Disconnect it."
                    .into();
        }
    });
    let (_, mut app) = open(mock, Store::sample(), false);
    let shown = screen(&mut app);
    let heading = shown
        .lines()
        .position(|l| l.contains("Connected folders"))
        .unwrap();
    for i in 0..2 {
        let line = shown.lines().nth(heading + 1 + i).unwrap();
        assert!(line.contains(&format!("/project-{i}")), "{line}");
        let (_, problem) = line.split_once("! ").unwrap();
        assert!(problem.width() <= 38 && problem.ends_with('…'), "{line}");
    }
    key(&mut app, Down);
    let chosen = screen(&mut app);
    assert!(
        chosen.contains("Disconnect") && chosen.contains("it."),
        "{chosen}"
    );
    let wide = text(&draw(&mut app, 120, 40));
    assert!(
        wide.lines()
            .nth(17)
            .unwrap()
            .contains("    The folder is on"),
        "{wide}"
    );
}

#[test]
fn a_finished_action_waits_for_the_next_read_but_a_failure_can_be_retried() {
    let mock = Arc::new(sample(|_| {}));
    let (tx, rx) = std::sync::mpsc::channel();
    let (refresh, asked) = std::sync::mpsc::channel();
    let mut app = Tui::new(
        mock.clone(),
        Jobs::Threads {
            send: ordered(tx),
            refresh,
        },
        Store::sample(),
        Words::EN,
    );
    app.apply(rx.recv().unwrap());
    let first = mock.snapshot();
    app.apply(Msg::Snapshot(first.clone()));
    keys(&mut app, &[End, Char('r'), Enter]);
    app.apply(rx.recv().unwrap());
    assert!(screen(&mut app).contains("Enter Moving"));
    key(&mut app, Enter);
    assert!(app.apply(Msg::Refreshed(asked.try_iter().count(), first)));
    assert!(screen(&mut app).contains("Enter Keep this file"));
    app.apply(Msg::Snapshot(mock.snapshot()));
    assert!(screen(&mut app).contains("src/main.rs"));
    *mock.failure.lock().unwrap() = Some("disk full".into());
    key(&mut app, Enter);
    app.apply(rx.recv().unwrap());
    let failed = screen(&mut app);
    assert!(failed.contains("disk full") && failed.contains("Enter Keep this file"));
    assert_eq!(mock.asked().len(), 2);
}

#[test]
fn a_failed_read_keeps_the_name_and_path_but_closes_questions() {
    for start in [Char('n'), Char('f')] {
        let (mock, mut app) = main_screen();
        key(&mut app, start);
        app.event(Event::Paste("work-shop".into()));
        app.apply(Msg::Snapshot(Err(Trouble::ServiceOff)));
        app.apply(Msg::Snapshot(mock.snapshot()));
        assert!(screen(&mut app).contains("work-shop"));
    }
    let (mock, mut app) = main_screen();
    keys(&mut app, &[End, Char('r')]);
    app.apply(Msg::Snapshot(Err(Trouble::ServiceOff)));
    app.apply(Msg::Snapshot(mock.snapshot()));
    assert!(!screen(&mut app).contains("config.toml"));
    key(&mut app, Esc);
    path(&mut app, "work");
    app.checked("work", Some("work".into()));
    app.apply(Msg::Snapshot(Err(Trouble::ServiceOff)));
    app.apply(Msg::Snapshot(mock.snapshot()));
    assert!(!screen(&mut app).contains("연결할까요?"));
}

#[test]
fn the_cursor_moves_and_deletes_one_whole_letter_at_a_time() {
    for letter in ["\u{1112}\u{1161}\u{11ab}", "e\u{301}"] {
        let (_, mut app) = main_screen();
        path(&mut app, &format!("a{letter}{letter}"));
        key(&mut app, Left);
        let buf = draw(&mut app, 80, 24);
        assert!(
            buf.content.iter().any(|cell| {
                cell.symbol() == letter && cell.modifier.contains(Modifier::REVERSED)
            }),
            "{buf:?}"
        );
        keys(&mut app, &[Left, Right, Delete]);
        assert_eq!(
            key(&mut app, Enter),
            Some(Effect::Check(format!("a{letter}")))
        );
        assert_eq!(key(&mut app, Backspace), Some(Effect::Inside("a".into())));
    }
}

#[test]
fn inserting_a_letter_before_a_combining_mark_keeps_the_cursor_after_both() {
    let (_, mut app) = main_screen();
    path(&mut app, "\u{301}");
    keys(&mut app, &[Home, Char('e')]);
    assert_eq!(
        key(&mut app, Backspace),
        Some(Effect::Inside(String::new()))
    );
}

#[test]
fn a_single_grapheme_can_be_wider_than_the_text_field() {
    let (_, mut app) = main_screen();
    let letter = "\u{1100}".repeat(40);
    path(&mut app, &letter);
    key(&mut app, Home);
    draw(&mut app, 40, 12);
    assert_eq!(key(&mut app, Delete), Some(Effect::Inside(String::new())));
}

#[test]
fn the_terminal_cursor_follows_only_the_focused_text_field() {
    let (_, mut app) = main_screen();
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    for (code, position) in [
        (Char('n'), Some((19, 5))),
        (Left, Some((18, 5))),
        (Tab, None),
        (Esc, None),
        (Char('f'), Some((14, 10))),
        (Char('한'), Some((16, 10))),
        (Left, Some((14, 10))),
        (Esc, None),
    ] {
        key(&mut app, code);
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let backend = terminal.backend();
        assert_eq!(backend.cursor_visible(), position.is_some());
        if let Some(at) = position {
            assert_eq!(backend.cursor_position(), at.into());
            assert!(backend.buffer()[at].modifier.contains(Modifier::REVERSED));
        }
    }
}

#[test]
fn a_hidden_failure_waits_until_the_terminal_is_large_enough() {
    let (mock, mut app) = main_screen();
    *mock.failure.lock().unwrap() = Some("could not stop".into());
    key(&mut app, Char('s'));
    draw(&mut app, 39, 11);
    assert_eq!(key(&mut app, Down), None);
    assert_eq!(key(&mut app, Char('q')), Some(Effect::Quit));
    let ctrl = KeyEvent::new(Char('c'), KeyModifiers::CONTROL);
    assert_eq!(app.event(Event::Key(ctrl)), Some(Effect::Quit));
    assert!(screen(&mut app).contains("could not stop"));
    keys(&mut app, &[Esc, Char('n')]);
    draw(&mut app, 39, 11);
    assert_eq!(key(&mut app, Char('q')), Some(Effect::Quit));
}

fn wheel(app: &mut Tui, kind: MouseEventKind) {
    app.event(Event::Mouse(MouseEvent {
        kind,
        column: 8,
        row: 10,
        modifiers: KeyModifiers::NONE,
    }));
}

#[test]
fn the_wheel_cannot_dismiss_a_failure_or_change_which_file_to_keep() {
    let (mock, mut app) = main_screen();
    *mock.failure.lock().unwrap() = Some("could not stop".into());
    key(&mut app, Char('s'));
    wheel(&mut app, MouseEventKind::ScrollDown);
    assert!(screen(&mut app).contains("could not stop"));
    *mock.failure.lock().unwrap() = None;
    keys(&mut app, &[Esc, End, Char('r')]);
    wheel(&mut app, MouseEventKind::ScrollUp);
    key(&mut app, Enter);
    assert!(matches!(
        mock.asked()[1],
        Action::Resolve {
            keep: Keep::Computer,
            ..
        }
    ));
}

#[test]
fn the_wheel_scrolls_folders_and_text_without_moving_focus() {
    let (_, mut app) = main_screen();
    wheel(&mut app, MouseEventKind::ScrollDown);
    assert!(screen(&mut app).contains("› ~/work/hello"));
    keys(&mut app, &[Esc, Char('n')]);
    wheel(&mut app, MouseEventKind::ScrollDown);
    key(&mut app, Char('x'));
    assert!(screen(&mut app).contains("dev-2x"));
    keys(&mut app, &[Esc, Char('?')]);
    let first = draw(&mut app, 40, 12);
    wheel(&mut app, MouseEventKind::ScrollDown);
    assert_ne!(first, draw(&mut app, 40, 12));
    wheel(&mut app, MouseEventKind::ScrollUp);
    assert_eq!(first, draw(&mut app, 40, 12));
}

#[test]
fn pictures_can_be_chosen_from_the_main_screen_and_from_help() {
    let (_, mut app) = main_screen();
    key(&mut app, Char('v'));
    let shown = screen(&mut app);
    assert!(shown.contains("그림 방식"));
    assert!(shown.contains("› 자동"));
    assert!(shown.contains("지금: 텍스트 모드"));
    keys(&mut app, &[Down, Enter, Char('?'), Char('v')]);
    assert!(screen(&mut app).contains("› 텍스트 모드"));
    keys(&mut app, &[Down, Esc, Char('v')]);
    assert!(screen(&mut app).contains("› 텍스트 모드"));
    keys(&mut app, &[Down, Enter]);
    assert!(screen(&mut app).contains("이 터미널은 그림을 보여 주지 못합니다."));
}

#[test]
fn a_delete_answer_needs_a_pause_after_even_an_ignored_key() {
    use std::time::{Duration, Instant};
    let (mock, mut app) = main_screen();
    let start = Instant::now();
    let mut press = |ms, code: KeyCode| {
        app.event_at(Event::Key(code.into()), start + Duration::from_millis(ms))
    };
    press(0, Tab);
    press(0, Char('2'));
    press(1, Char('d'));
    press(300, Char('y'));
    press(599, Char('y'));
    press(898, Char('ㅛ'));
    assert!(mock.asked().is_empty());
    press(1198, Char('y'));
    assert_eq!(mock.asked(), [Action::Delete("2".into())]);
}

#[test]
fn the_language_panel_changes_the_screen_without_losing_the_sandbox() {
    let (_, mut app) = main_screen();
    keys(&mut app, &[Char('?'), Char('i')]);
    assert!(screen(&mut app).contains("언어 · Language"));
    keys(&mut app, &[Home, Down, Enter, Esc]);
    let shown = screen(&mut app);
    assert!(
        shown.contains("dev") && shown.contains("New sandbox"),
        "{shown}"
    );
}

#[test]
fn control_c_works_on_non_latin_keyboards() {
    for c in ['ㅊ', 'с', 'ψ', 'ؤ', 'ב', 'แ'] {
        let (_, mut app) = main_screen();
        let key = KeyEvent::new(Char(c), KeyModifiers::CONTROL);
        assert_eq!(app.event(Event::Key(key)), Some(Effect::Quit), "{c}");
    }
}

#[path = "tui/navigation.rs"]
mod navigation;

#[path = "tui/guest.rs"]
mod guest;

#[path = "tui/ai.rs"]
mod ai;

#[test]
fn first_setup_shows_the_exact_commands_and_returns_to_the_steps() {
    let (_, mut app) = open(Mock::new(Err(Trouble::NoCommand)), Store::sample(), false);
    let page = screen(&mut app);
    assert!(page.contains("Set up Firecrab"));
    assert!(page.contains("Start setup"));
    key(&mut app, Char('v'));
    let lines = text(&draw(&mut app, 120, 30));
    assert!(lines.contains("service install"));
    assert!(matches!(
        key(&mut app, Char('c')),
        Some(Effect::CopyOutput(_))
    ));
    key(&mut app, Esc);
    assert!(screen(&mut app).contains("Show commands"));
    app.apply(Msg::Snapshot(Ok(Snapshot::default())));
    assert!(!screen(&mut app).contains("Start setup"));
}

#[test]
fn delete_on_a_running_sandbox_confirms_the_whole_sequence() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let settings = serde_json::json!({"guided":true,"tips":false,"icons":{
        "vm:1":"line:bolt","container:1/db":"line:shield","vm:2":"line:box"
    }});
    std::fs::write(&file, settings.to_string()).unwrap();
    let (mock, mut app) = open(sample(|_| {}), Store::at(file.clone()), true);
    key(&mut app, Char('d'));
    assert!(screen(&mut app).contains("dev 샌드박스를 끄고 삭제할까요?"));
    key(&mut app, Char('y'));
    assert_eq!(
        mock.asked(),
        [Action::Stop("1".into()), Action::Delete("1".into())]
    );
    let saved = Store::at(file);
    assert_eq!(saved.icons().values().len(), 1);
    assert!(saved.icons().chosen("vm:2").is_some());
}

#[test]
fn service_details_open_by_click_and_keep_the_original_response_for_copy() {
    let (mock, mut app) = open(Mock::basic(), Store::sample(), false);
    let raw = r#"HTTP 500: {"error":{"message":"Disk unavailable","requestId":"example"}}"#;
    *mock.failure.lock().unwrap() = Some(raw.into());
    keys(&mut app, &[Tab, Char('2'), Char('s')]);
    let page = screen(&mut app);
    assert!(!page.contains("requestId"));
    let x = page.lines().last().unwrap().find("d Details").unwrap();
    click(&mut app, x as u16, 23);
    assert!(screen(&mut app).contains("requestId"));
    assert!(matches!(key(&mut app,Char('c')),Some(Effect::CopyOutput(v)) if v == raw));
}

#[test]
fn ssh_keys_work_from_the_sidebar_with_keys_and_clicks() {
    let (_, mut app) = open(Mock::interactive(), Store::sample(), false);
    let first = screen(&mut app);
    let row = first
        .lines()
        .position(|line| line.starts_with("  K │"))
        .unwrap();
    click(&mut app, 2, row as u16);
    let body = text(&draw(&mut app, 120, 52));
    assert!(
        body.contains("SSH keys") && body.contains("id_ed25519"),
        "{body}"
    );
    fn choose(app: &mut Tui, caption: &str) -> Effect {
        let body = text(&draw(app, 120, 72));
        let (row, line) = body
            .lines()
            .enumerate()
            .find(|(_, line)| line.contains(caption))
            .unwrap();
        let start = line.split_once(caption).unwrap().0.width();
        click(app, start as u16, row as u16)
    }
    key(&mut app, Enter);
    assert_eq!(
        choose(&mut app, "dev · No key"),
        Effect::CopyOutput("ssh dev.firecrab".into())
    );
    choose(&mut app, "Connect key · Create a new key");
    keys(&mut app, &[Down, Down, Down, Enter]);
    assert!(
        matches!(choose(&mut app, "dev · dev"), Effect::CopyOutput(k) if k=="ssh dev.firecrab")
    );
    assert!(matches!(key(&mut app, Down), Some(Effect::Redraw)));
    assert!(
        matches!(key(&mut app, Enter), Some(Effect::CopyOutput(k)) if k.starts_with("ssh-ed25519 "))
    );
    choose(&mut app, "Check connection");
    assert!(text(&draw(&mut app, 120, 52)).contains("octo-dev"));
    choose(&mut app, "Delete key");
    assert!(screen(&mut app).contains("Delete the key from dev?"));
    keys(&mut app, &[Esc, Enter, Enter]);
    assert!(text(&draw(&mut app, 120, 52)).contains("dev · No key"));
}

#[path = "tui/edit.rs"]
mod edit;

#[test]
fn the_menu_opens_a_terminal_while_the_card_asks_about_the_kernel() {
    let (_, mut app) = open(Mock::sample().with_kernels(), Store::sample(), false);
    draw(&mut app, 120, 40);
    key(&mut app, Char('+'));
    assert!(text(&draw(&mut app, 120, 40)).contains("Restart and change"));
    // Enter belongs to the question, the entry of the menu does not.
    assert!(!matches!(key(&mut app, Enter), Some(Effect::Shell { .. })));
    keys(&mut app, &[Tab, Char(' ')]);
    assert!(text(&draw(&mut app, 120, 40)).contains(Words::EN.t("controls.resources")));
    assert!(matches!(
        key(&mut app, Enter),
        Some(Effect::Shell { vm, .. }) if vm == "1"
    ));
}

#[test]
fn kernels_and_ssh_have_distinct_sidebar_links_and_the_switch_starts_on() {
    let (_, mut app) = open(Mock::sample().with_kernels(), Store::sample(), false);
    let row = screen(&mut app)
        .lines()
        .position(|line| line.starts_with("  k │"))
        .unwrap();
    click(&mut app, 2, row as u16);
    let page = text(&draw(&mut app, 125, 65));
    assert!(
        page.contains("Update all") && page.contains("[●] Automatically"),
        "{page}"
    );
    key(&mut app, Enter);
    let page = text(&draw(&mut app, 125, 65));
    assert!(
        page.contains("Restart dev") && !page.contains("Restart legacy"),
        "{page}"
    );
    key(&mut app, Esc);
    keys(&mut app, &[End, Up, Enter]);
    let page = text(&draw(&mut app, 125, 65));
    assert!(page.contains("[ ] Automatically"), "{page}");
}
