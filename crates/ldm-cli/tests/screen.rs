//! The full screen in a real terminal, with the real engine and a real server.
#![cfg(unix)]

mod support;

use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use ldm_ipc::protocol::{Empty, Get, Id, List, Pause};
use ldm_ipc::types::{DownloadState, Priority};
use ldm_testserver::{Resource, TestServer, content_for};
use rustix::process::{Pid, Signal, kill_process};
use support::*;

const MB: u64 = 1_000_000;

/// Large enough to be still running at the end of a test.
fn endless(server: &TestServer, path: &str) -> String {
    server.mount(path, Resource::new(content_for(path, 500 * MB)).throttle(200_000)).url()
}

fn signal(pid: u32, signal: Signal) {
    kill_process(Pid::from_raw(pid as i32).unwrap(), signal).unwrap();
}

/// A terminal marks what is pasted.
fn pasted(text: &str) -> String {
    format!("\x1b[200~{text}\x1b[201~")
}

#[test]
fn a_download_from_start_to_end() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let mut screen = home.screen(&[]);
    screen.wait_for("No downloads");

    // Add
    screen.send(pasted(&endless(&server, "/movie.mkv")));
    screen.wait_for("Add download");
    screen.wait_for("/movie.mkv");
    screen.send("\r");
    screen.wait_for("Added movie.mkv");

    // Watch
    screen.wait_until("a speed", |text| {
        text.lines().any(|line| line.contains("movie.mkv") && line.contains("%") && line.contains("kB/s"))
            || text.lines().any(|line| line.contains("movie.mkv") && line.contains("MB/s"))
    });

    // Priority
    let mut client = home.client();
    let mut get = || client.call::<Get>(Id { id: 1 }).unwrap();
    screen.send("+");
    screen.wait_for("▲");
    assert_eq!(get().priority, Priority::High);

    // Details
    screen.send("\r");
    screen.wait_for("Parts");
    screen.wait_for("connections, ► marks where they are");
    screen.wait_for("127.0.0.1");
    screen.wait_for("now");
    screen.send("G");
    screen.wait_for("Can resume   Yes");
    screen.send("\x1b");
    screen.wait_for("All 1");

    // Pause and resume
    screen.send(" ");
    screen.wait_for("Paused");
    assert_eq!(get().state, DownloadState::Paused);
    screen.send(" ");
    eventually("the download to go on", || get().state.is_active());

    // Limit
    screen.send("l100k\r");
    eventually("the limit", || get().speed_limit == 100_000);

    // Remove
    screen.send("d");
    screen.wait_for("is not finished");
    screen.send("y");
    screen.wait_for("No downloads");
    assert_eq!(fs::read_dir(home.path().join("Downloads")).unwrap().count(), 0);

    // Quit
    screen.send("q");
    assert!(screen.wait_for_exit().success());
    screen.assert_restored();
}

#[test]
fn a_finished_file_can_be_deleted_with_its_entry() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let file = server.file("/report.pdf", 5000);
    let mut screen = home.screen(&["tui", &file.url()]);
    // The link from the command line waits in the form.
    screen.wait_for("/report.pdf");
    screen.send("\r");
    screen.wait_for("Completed · 5.0 kB");
    let path = home.path().join("Downloads/report.pdf");
    file.content().assert_file(&path);
    screen.send("d");
    screen.wait_for("[ Remove and delete file ]");
    screen.send("f");
    screen.wait_for("No downloads");
    // The list does not wait for the drive.
    eventually("the end of the file", || !path.exists());
}

#[test]
fn many_links_from_a_pattern_and_from_a_page() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    for name in ["/a1.bin", "/a2.bin", "/a3.bin", "/notes.pdf"] {
        server.file(name, 1000);
    }
    let html =
        "<title>Course</title><a href='a1.bin'>First</a><a href='notes.pdf'>Notes</a><a href='b.html'>B</a>";
    server.mount("/", Resource::html(html));
    let mut screen = home.screen(&[]);
    screen.wait_for("No downloads");
    screen.send(pasted(&server.url("/a[1-3].bin")));
    screen.wait_for("3 links, from a1.bin to a3.bin");
    screen.send("\r");
    screen.wait_for("Added 3 downloads");

    screen.send("p");
    screen.wait_for("Links on a page");
    screen.send(format!("{}\r", server.url("/")));
    screen.wait_for("2 of 3 chosen, for the folder “Course”");
    screen.send("\r");
    // One of them is there already.
    screen.wait_for("Already in the list");
    screen.send("n");
    screen.wait_for("notes.pdf");
    let path = home.path().join("Downloads/Course/notes.pdf");
    eventually("the file", || path.exists());
    assert_eq!(home.client().call::<List>(Empty {}).unwrap().len(), 4);

    screen.send("n");
    screen.wait_for("Rename");
    screen.send("-1\r");
    screen.wait_for("Renamed to notes-1.pdf");
    screen.send(format!("M\x15{}\r", home.path().join("elsewhere").display()));
    screen.wait_for("Moved to");
    assert!(home.path().join("elsewhere/notes-1.pdf").exists());
}

#[test]
fn plans_are_seen_and_changed() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    // Closed now, whatever the time is.
    home.run(&["add", &endless(&server, "/first.bin"), "--at", "+2h"]);
    let clock = |distance: &str| {
        let text = home.run(&["start", "1", "--at", distance]);
        text.trim().rsplit(' ').next().unwrap().to_owned()
    };
    let window = format!("{}-{}", clock("+2h"), clock("+3h"));
    home.run(&["settings", "download-hours", &window]);
    let mut screen = home.screen(&[]);
    screen.wait_for("Downloads wait until ");
    screen.wait_for("Starts ");
    screen.send("!");
    screen.wait_for("/s");

    screen.send("S");
    screen.wait_for("Slow mode is on: 1.0 MB/s at most");
    screen.send("w");
    screen.wait_for("[x] Nothing");
    screen.send("\x1b[B\r");
    screen.wait_for("When everything is done, the computer goes to sleep");
    screen.send("S");
    screen.wait_until("the end of the slow mode", |text| !text.contains("1.0 MB/s at most"));

    // Only its log hears about it: this engine has a state folder of its own.
    screen.send("dy");
    screen.wait_for("Goes to sleep in ");
    screen.send("w");
    screen.wait_until("the end of the countdown", |text| !text.contains("Goes to sleep"));

    screen.send(",");
    screen.wait_for("Sort into folders");
    screen.send("\x1b[B ");
    screen.wait_until("the switch", |text| {
        text.lines().any(|line| line.contains("Sort into folders") && line.contains("[x]"))
    });
    assert_eq!(home.run(&["settings", "sort-into-folders"]), "on\n");
}

#[test]
fn errors_stay_in_the_form() {
    let home = Home::new();
    let mut screen = home.screen(&[]);
    screen.wait_for("No downloads");
    screen.send("asftp://example.com/x\r");
    screen.wait_until("the reason", |text| text.contains("✗") && text.contains("ftp"));
    screen.wait_for("Add download");
    screen.send("\x1b");
    screen.wait_for("No downloads");
}

#[test]
fn it_follows_the_size_of_the_window() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    home.run(&["add", &endless(&server, "/large.iso"), "--limit", "200k"]);
    let mut screen = home.screen(&["tui"]);
    screen.wait_for("large.iso");
    assert!(!screen.text().contains("Parts"));
    screen.resize(140, 40);
    screen.wait_for("Parts");
    screen.wait_for("About");
    screen.resize(60, 15);
    screen.wait_until("the list alone", |text| text.contains("Time left") && !text.contains("Parts"));
    screen.resize(20, 4);
    screen.wait_for("Please make");
    screen.resize(80, 24);
    screen.wait_for("Statistics");

    // A key that comes together with a new size must not get lost.
    for round in 0..30 {
        let (key, expected) = if round % 2 == 0 { ("s", "Last ") } else { ("s", "Time left") };
        screen.resize(80 + round % 7, 24);
        screen.send(key);
        screen.wait_for(expected);
    }
}

#[test]
fn it_survives_a_crash_and_a_stop_of_the_engine() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    home.run(&["add", &endless(&server, "/large.iso")]);
    let mut screen = home.screen(&["tui"]);
    screen.wait_for("large.iso");

    let crashed = home.engine_pid();
    signal(crashed, Signal::KILL);
    screen.wait_for("Reconnecting to the download engine");
    screen.wait_until("the engine to be back", |text| {
        !text.contains("Reconnecting") && text.contains("large.iso") && text.contains("/s")
    });
    assert_ne!(home.engine_pid(), crashed);
    // Commands use another connection, which has to notice as well.
    screen.send(" ");
    screen.wait_for("Paused");

    assert!(home.run(&["stop"]).contains("Stopped"));
    screen.wait_for("The download engine was stopped");
    thread::sleep(Duration::from_millis(1500));
    assert!(!home.paths().socket.exists(), "it must not start the engine unasked");
    screen.send("r");
    screen.wait_until("the engine", |text| {
        !text.contains("was stopped") && !text.contains("Starting") && text.contains("Paused")
    });
    screen.send(" ");
    screen.wait_for("/s");
    home.run(&["stop"]);
    screen.wait_for("The download engine was stopped");
    screen.send("q");
    assert!(screen.wait_for_exit().success());
    assert!(!screen.text().contains("continue"), "{}", screen.text());
}

#[test]
fn the_terminal_is_given_back_whatever_happens() {
    let home = Home::new();
    home.run(&["list"]);

    for number in [Signal::TERM, Signal::INT, Signal::HUP, Signal::QUIT] {
        let mut screen = home.screen(&["tui"]);
        screen.wait_for("No downloads");
        signal(screen.child.id(), number);
        assert_eq!(screen.wait_for_exit().signal(), Some(number.as_raw()));
        screen.assert_restored();
    }

    let mut screen = home.screen(&["tui"]);
    screen.wait_for("No downloads");
    screen.send("\x03");
    assert!(screen.wait_for_exit().success());
    screen.assert_restored();

    let mut command = home.ldm(&["tui"]);
    command.env("LDM_TEST_PANIC", "1");
    let mut screen = Pty::start(command, 80, 24);
    screen.wait_for("No downloads");
    screen.send("\x1b[24~");
    assert_eq!(screen.wait_for_exit().code(), Some(101));
    screen.assert_restored();
    screen.wait_for("asked to panic");
}

#[test]
fn a_shell_can_stop_and_continue_it() {
    let home = Home::new();
    home.run(&["list"]);
    let mut shell = home.command("bash");
    shell
        .args(["--norc", "--noprofile", "-i"])
        .env("PS1", "ready> ")
        .env("BASH_SILENCE_DEPRECATION_WARNING", "1");
    shell.env("HISTFILE", "");
    let mut screen = Pty::start(shell, 80, 24);
    // Older prompts stay on the screen.
    let is_ready = |text: &str| text.trim_end().ends_with("ready>");
    screen.wait_until("the prompt", is_ready);
    for _ in 0..2 {
        screen.send(format!("{LDM} tui\r"));
        screen.wait_for("No downloads");
        screen.send("\x1a");
        screen.wait_until("the shell", |text| text.contains("Stopped") && is_ready(text));
        // In the modes that the shell had set.
        screen.send("stty -a | tr ';' '\\n' | grep -c ' icanon\\|^icanon\\| echo '\r");
        screen.wait_until("the modes of the shell", |text| {
            is_ready(text) && text.lines().any(|line| line.trim() == "1" || line.trim() == "2")
        });
        screen.send("fg\r");
        screen.wait_until("the screen", |text| text.contains("No downloads") && !text.contains("ready>"));
        screen.send("q");
        screen.wait_until("the end", is_ready);
        screen.send("clear\r");
        screen.wait_until("an empty screen", |text| !text.contains("Stopped") && is_ready(text));
    }
}

#[test]
fn it_ends_when_the_terminal_is_gone() {
    let home = Home::new();
    home.run(&["list"]);
    for controls in [true, false] {
        let mut screen = Pty::start_with(home.ldm(&["tui"]), 80, 24, controls);
        screen.wait_for("No downloads");
        screen.hang_up();
        let start = Instant::now();
        screen.wait_for_exit();
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}

#[test]
fn a_terminal_that_takes_nothing_cannot_hold_it() {
    let home = Home::new();
    home.run(&["list"]);
    // If it controlled the terminal, the Mac would let it end only after somebody has read the rest.
    let mut screen = Pty::start_with(home.ldm(&["tui"]), 80, 24, false);
    screen.wait_for("No downloads");
    screen.stop_reading();
    // Far more than the system keeps for a terminal, so that a write has to wait. The Mac keeps no
    // more than 1024 keys.
    for _ in 0..300 {
        screen.send("s?\x0c");
    }
    thread::sleep(Duration::from_millis(500));
    signal(screen.child.id(), Signal::TERM);
    assert_eq!(screen.wait_for_exit().signal(), Some(Signal::TERM.as_raw()));
}

#[test]
fn an_idle_screen_does_nothing() {
    let home = Home::new();
    let screen = home.screen(&["tui"]);
    screen.wait_for("No downloads");
    thread::sleep(Duration::from_millis(500));
    let before = screen.received();
    thread::sleep(Duration::from_secs(3));
    assert_eq!(screen.received(), before, "it draws without a reason");
    #[cfg(target_os = "linux")]
    {
        let ticks = cpu_ticks(screen.child.id());
        thread::sleep(Duration::from_secs(2));
        assert!(cpu_ticks(screen.child.id()) - ticks <= 1);
    }
}

/// Hundredths of a second.
#[cfg(target_os = "linux")]
fn cpu_ticks(pid: u32) -> u64 {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    let fields: Vec<&str> = stat.rsplit(')').next().unwrap().split_whitespace().collect();
    fields[11].parse::<u64>().unwrap() + fields[12].parse::<u64>().unwrap()
}

#[test]
fn hostile_names_from_a_server_stay_harmless() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    let name = "evil%1B%5D0%3Bowned%07%1B%5B2J%E2%80%AEgpj.exe";
    let resource = Resource::new(content_for("/x", 1000));
    let evil = server.mount("/x", resource.disposition(format!("attachment; filename*=UTF-8''{name}")));
    home.run(&["add", &evil.url()]);
    let screen = home.screen(&["tui"]);
    screen.wait_for("Completed");
    let row = screen.line("Completed").unwrap();
    assert!(row.contains("evil") && row.contains("gpj.exe"), "{row}");
    assert!(screen.text().contains("Downloads") && screen.text().contains("q Quit"));
}

#[test]
fn a_mouse_works() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    for name in ["/one.bin", "/two.bin", "/three.bin"] {
        home.run(&["add", &server.file(name, 1000).url()]);
    }
    let mut screen = home.screen(&["tui"]);
    screen.wait_for("three.bin");
    let row = screen.text().lines().position(|line| line.contains("one.bin")).unwrap() + 1;
    let click = format!("\x1b[<0;8;{row}M\x1b[<0;8;{row}m");
    screen.send(&click);
    screen.wait_until("the selection", |text| {
        text.lines().any(|line| line.starts_with("▌") && line.contains("one.bin"))
    });
    // Long enough to be no double click with the one before.
    thread::sleep(Duration::from_millis(600));
    screen.send(click.repeat(2));
    screen.wait_for("‹ one.bin");
}

#[test]
fn plain_ldm_shows_the_help_without_a_terminal() {
    let home = Home::new();
    let (code, help, _) = outcome(&home.ldm(&[]).output().unwrap());
    assert_eq!(code, Some(0));
    assert!(help.starts_with("Download manager for the terminal."));
    let (code, _, error) = outcome(&home.ldm(&["tui"]).output().unwrap());
    assert_eq!(code, Some(1));
    assert!(error.contains("needs a terminal"), "{error}");
    // Nor on a terminal that cannot move its cursor.
    let mut command: Command = home.ldm(&[]);
    command.env("TERM", "dumb");
    let mut screen = Pty::start(command, 80, 60);
    screen.wait_for("Exit status");
    assert!(screen.wait_for_exit().success());
    assert!(!home.paths().socket.exists(), "help needs no engine");
}

#[test]
fn quitting_right_after_a_command_still_carries_it_out() {
    let (home, server) = (Home::new(), TestServer::start_blocking());
    home.run(&["add", &endless(&server, "/large.iso")]);
    let mut screen = home.screen(&["tui"]);
    screen.wait_for("large.iso");
    screen.send("q");
    assert!(screen.wait_for_exit().success());
    screen.wait_for("Downloads continue in the background.");
    let mut screen = home.screen(&["tui"]);
    screen.wait_for("large.iso");
    screen.send(" q");
    assert!(screen.wait_for_exit().success());
    let downloads = home.client().call::<List>(Empty {}).unwrap();
    assert_eq!(downloads[0].state, DownloadState::Paused);
    // What is paused already stays so.
    let _ = home.client().call::<Pause>(Id { id: 1 });
}
