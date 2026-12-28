#!/usr/bin/python3
"""Uses the app like a person with a keyboard, a mouse or a screen reader would.

    run.py                 all tests, several at the same time
    run.py NAME…           only these
    run.py --screenshots DIRECTORY

Needs sway, grim, xkbcli (libxkbcommon), at-spi2-core and python-gobject, and the programs in
target/debug; `make test-linux-ui` builds them. Everything runs in a folder and a session of its own.
"""

import argparse
import base64
import hashlib
import re
import subprocess
import sys
import time
import traceback
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

from session import ROOT, Session, wait_for  # noqa: E402

MAGNET = "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c&dn=Big+Buck+Bunny"
HASH = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
TORRENT = b"d4:infod6:lengthi1e4:name1:a12:piece lengthi1e6:pieces20:aaaaaaaaaaaaaaaaaaaaee"
TESTS = {}


def test(function):
    TESTS[function.__name__] = function
    return function


class Case:
    """An app in a session, with everything a test needs."""

    def __init__(self, session):
        from view import View

        self.session = session
        self.engine = session.engine
        self.view = View(session)

    def real_engine(self, **settings):
        self.server = self.session.start_server()
        self.session.start_app()
        wait_for(self.session.is_answering, "the start of the engine")
        self.engine.call("settings.update", download_dir=str(self.session.downloads), **settings)
        wait_for(lambda: self.view.is_there("No Downloads"), "the empty list")

    def fake_engine(self, scene, *arguments, **environment):
        self.session.start_fake_engine(scene)
        self.session.start_app(*arguments, **environment)

    def add(self, path, **more):
        return self.engine.call("download.add", url=self.server + path, **more)

    def row(self, name):
        return self.view.find(name, "list item")

    def has_row(self, name):
        return self.view.is_there(name, "list item")


@test
def adding_a_link_with_the_keyboard(case):
    case.real_engine()
    case.view.key("ctrl+n")
    case.view.type(case.server + "/plain.bin")
    case.view.key("Return")
    case.view.is_gone("Add Download", "dialog")
    case.row("plain.bin")
    wait_for(lambda: case.engine.state("plain.bin") == "completed", "the end of the download")
    content = (case.session.downloads / "plain.bin").read_bytes()
    expected = subprocess.run(
        [case.session.programs / "ldm-testserver", "--sha256", "/plain.bin"], capture_output=True, text=True
    ).stdout.split()[0]
    assert hashlib.sha256(content).hexdigest() == expected


@test
def all_options_arrive_at_the_engine(case):
    case.real_engine()
    view = case.view
    case.session.resize(1000, 960)
    view.key("ctrl+n")
    view.type(case.server + "/slow.bin")
    view.click("More Options")
    view.click("File Name (Optional)")
    view.type("renamed.bin")
    view.click("Checksum (Optional)")
    view.type(HASH[:-1])
    view.find("Checksum: 63 of the 64 characters of SHA-256")
    view.type(HASH[-1])
    view.find("Checksum: SHA-256")
    view.click("Start Paused")
    view.click("Add", "button")
    info = wait_for(lambda: case.engine.downloads().get("renamed.bin"), "the new download")
    assert info["state"] == "paused", info["state"]
    details = case.engine.call("download.details", id=info["id"])
    assert details["checksum"] == f"sha256:{HASH}", details["checksum"]


@test
def mirrors_help_and_say_what_they_do(case):
    case.real_engine()
    view = case.view
    case.session.resize(1200, 900)
    view.key("ctrl+n")
    view.type(case.server + "/mirrored.bin")
    view.click("More Options")
    view.click("Mirrors (Optional)")
    other = case.server.replace("127.0.0.1", "localhost")
    view.type(f"{other}/mirror-a.bin {other}/mirror-damaged.bin")
    view.find("Mirrors: 2")
    view.click("Add", "button")
    view.click("mirrored.bin", "list item")
    wait_for(lambda: len(view.find_all("localhost")) >= 2, "both mirrors")
    view.find("Mirror · ")
    view.find("Original server · ")


@test
def a_checksum_that_does_not_match_is_an_error(case):
    case.real_engine()
    case.add("/small.bin", checksum=f"sha256:{HASH}")
    view = case.view
    wait_for(lambda: case.engine.state("small.bin") == "failed", "the error")
    view.click("small.bin", "list item")
    view.find("The file does not match its SHA-256 checksum")
    view.find("Start Over", "button")
    view.find("SHA-256 Checksum")
    case.add("/digest.bin")
    wait_for(lambda: case.engine.state("digest.bin") == "completed", "the download")
    wait_for(lambda: "verified" in case.row("digest.bin").get_description(), "the mark for a verified file")


@test
def details_follow_the_download(case):
    case.real_engine()
    case.add("/slow.bin", speed_limit=400_000)
    case.add("/changing.bin", start_paused=True)
    view = case.view
    case.session.resize(1200, 900)
    case.row("changing.bin")
    view.click("slow.bin", "list item")
    chart = view.find("Speed: ", "image", 8).get_name()
    assert "limited to 400.0 kB/s" in chart, chart
    view.find("Map of the file: ", "image")
    view.find("127.0.0.1")
    wait_for(lambda: view.find("Speed: ", "image").get_name() != chart, "new values in the chart")
    # The arrow keys leaf through the downloads.
    view.key("Up")
    wait_for(lambda: view.is_there("changing.bin", "heading"), "the details of the other download")
    view.key("Escape")
    view.is_gone(role="heading")


@test
def charts_can_be_read_with_the_keyboard(case):
    case.fake_engine("everyday")
    view = case.view
    case.session.resize(1200, 900)
    view.key("ctrl+t")
    view.find("Downloaded each day: ", "image")
    chart = view.find("Speed: ", "image")
    view.input.click(*view.middle(chart))
    wait_for(lambda: (view.focused() and view.focused().get_role_name()) == "image", "the focus on the chart")
    view.key("Left", "Left", "Page_Up", "Home", "End")
    assert view.is_there("Speed: ", "image")


@test
def priorities_with_the_keyboard(case):
    case.real_engine()
    case.add("/slow.bin", speed_limit=100_000)
    case.view.click("slow.bin", "list item")
    priority = lambda: case.engine.downloads()["slow.bin"]["priority"]
    case.view.key("ctrl+equal")
    wait_for(lambda: priority() == "high", "a high priority")
    wait_for(lambda: "high priority" in case.row("slow.bin").get_description(), "its mention for screen readers")
    case.view.key("ctrl+minus", "ctrl+minus")
    wait_for(lambda: priority() == "low", "a low priority")


@test
def several_at_once(case):
    case.real_engine()
    for path in ("/slow.bin", "/changing.bin", "/limited.bin"):
        case.add(path, speed_limit=100_000)
    states = lambda: {info["state"] for info in case.engine.downloads().values()}
    wait_for(lambda: states() == {"downloading"}, "the start")
    view = case.view
    case.row("limited.bin")
    view.click("Select Several", "button")
    view.click("slow.bin", "list item")
    view.click("changing.bin", "list item")
    view.find("2 Selected")
    view.click("Pause", "button")
    wait_for(lambda: case.engine.state("slow.bin") == case.engine.state("changing.bin") == "paused", "the pause")
    assert case.engine.state("limited.bin") == "downloading"
    view.key("ctrl+a")
    view.find("3 Selected")
    view.click("Resume", "button")
    wait_for(lambda: states() == {"downloading"}, "going on")
    view.click("Remove", "button")
    view.find("3 downloads removed")
    view.find("No Downloads")
    # Nothing is lost yet.
    assert len(case.engine.downloads()) == 3
    view.click("Undo", "button")
    case.row("slow.bin")
    wait_for(lambda: states() == {"downloading"}, "going on after the undo")


@test
def removing_becomes_final(case):
    case.real_engine()
    case.add("/slow.bin", speed_limit=100_000)
    case.add("/small.bin")
    wait_for(lambda: case.engine.state("small.bin") == "completed", "the download")
    view = case.view
    view.click("slow.bin", "list item")
    view.key("Delete")
    view.is_gone("slow.bin", "list item")
    assert case.engine.state("slow.bin") == "paused"
    wait_for(lambda: case.engine.state("slow.bin") is None, "the removal", 12)
    assert not list(case.session.downloads.glob("slow*")), "the partial file is still there"
    # Closing the app does not bring anything back.
    view.click("small.bin", "list item")
    view.key("Delete")
    view.is_gone("small.bin", "list item")
    case.session.close_app()
    wait_for(lambda: case.engine.state("small.bin") is None, "the removal")
    assert (case.session.downloads / "small.bin").exists(), "the finished file was deleted"


@test
def files_go_to_the_trash_and_come_back(case):
    case.real_engine()
    case.add("/small.bin")
    wait_for(lambda: case.engine.state("small.bin") == "completed", "the download")
    view, file = case.view, case.session.downloads / "small.bin"

    def trash():
        view.click("small.bin", "list item", "right")
        view.click("Move File to Trash")
        view.find("“small.bin” moved to the trash")
        view.is_gone("small.bin", "list item")

    trash()
    view.click("Undo", "button")
    case.row("small.bin")
    assert file.exists()
    trash()
    view.click("Dismiss", "button")
    wait_for(lambda: not file.exists(), "the move to the trash")
    assert (case.session.home / ".local/share/Trash/files/small.bin").exists()
    wait_for(lambda: case.engine.state("small.bin") is None, "the removal")


@test
def another_folder_helps_against_a_locked_one(case):
    case.real_engine(max_retries=0)
    view = case.view
    locked, other = case.session.home / "locked", case.session.home / "other"
    locked.mkdir()
    other.mkdir()
    locked.chmod(0o500)
    case.add("/small.bin", directory=str(locked), priority="high")
    wait_for(lambda: case.engine.state("small.bin") == "failed", "the error")
    view.click("small.bin", "list item")
    view.click("Choose Another Folder…", "button")
    view.find("Choose a Folder")
    time.sleep(0.5)
    view.type(str(other) + "/")
    time.sleep(0.5)
    view.click("Select", "button")
    wait_for((other / "small.bin").exists, "the file in the other folder")
    assert len(case.engine.call("download.list")) == 1
    assert case.engine.downloads()["small.bin"]["priority"] == "high"
    locked.chmod(0o700)


@test
def the_window_keeps_its_size(case):
    case.real_engine()
    case.session.resize(870, 610)
    case.session.close_app()
    case.session.start_app()
    size = case.session.window()["rect"]
    assert (size["width"], size["height"]) == (870, 610), size


@test
def errors_offer_what_helps(case):
    case.real_engine(max_retries=0)
    view = case.view
    case.session.resize(1200, 800)
    for path, reason, step in [
        ("/error-403.bin", "The server answered 403 Forbidden", "Open in Browser"),
        ("/error-500.bin", "The server answered 500", "Retry"),
    ]:
        name = path[1:]
        case.add(path)
        wait_for(lambda: case.engine.state(name) == "failed", "the error")
        view.click(name, "list item")
        view.find(reason)
        view.find(step, "button")
    # A folder that nobody can write to.
    locked = case.session.home / "locked"
    locked.mkdir()
    locked.chmod(0o500)
    case.add("/plain.bin", directory=str(locked))
    wait_for(lambda: case.engine.state("plain.bin") == "failed", "the error")
    view.click("plain.bin", "list item")
    view.find("No permission to write")
    view.find("Choose Another Folder…", "button")
    locked.chmod(0o700)


@test
def a_magnet_link_shows_its_files(case):
    case.fake_engine("everyday")
    view = case.view
    case.session.resize(1000, 900)
    view.key("ctrl+n")
    view.type(MAGNET)
    view.find("7 files, 915.2 MB")
    box = view.find("Extras", "check box")
    view.input.click(*view.middle(box))
    view.find("4 of 7 files, 691.2 MB")
    view.click("Add", "button")
    view.is_gone("Add Download", "dialog")
    added = max(case.engine.call("download.list"), key=lambda info: info["id"])
    assert added["kind"] == "torrent" and added["url"] == MAGNET
    torrent = case.engine.call("download.details", id=added["id"])["torrent"]
    assert [file["selected"] for file in torrent["files"]].count(False) == 3, torrent["files"]


@test
def torrent_files_come_from_the_command_line(case):
    torrent = case.session.home / "some file.torrent"
    torrent.write_bytes(TORRENT)
    case.fake_engine("empty", "some file.torrent")
    view = case.view
    view.find("7 files, 915.2 MB")
    # A second start hands over to the first and ends.
    second = subprocess.run(
        [case.session.programs / "ldm-gtk", torrent.as_uri(), MAGNET], env=case.session.environment, timeout=10
    )
    assert second.returncode == 0
    wait_for(lambda: MAGNET in text_of(view), "the magnet link")
    # As file managers and browsers do.
    subprocess.run(
        ["gdbus", "call", "--session", "--dest", "io.github.habibium.LibreDownloadManager",
         "--object-path", "/io/github/habibium/LibreDownloadManager",
         "--method", "org.freedesktop.Application.Open", "['https://a.test/opened.iso']", "{}"],
        env=case.session.environment, check=True, capture_output=True,
    )
    wait_for(lambda: "https://a.test/opened.iso" in text_of(view), "the opened link")
    wrong = subprocess.run(
        [case.session.programs / "ldm-gtk", "gopher://a.test"],
        env=case.session.environment, timeout=10, capture_output=True, text=True,
    )
    assert wrong.returncode == 2 and "Neither a link nor a torrent file" in wrong.stderr, wrong
    view.click("Add", "button")
    wait_for(lambda: len(case.engine.downloads()) >= 1, "the download")


def text_of(view):
    from view import Atspi

    fields = [field for field in view.find_all(role="text") if field.is_text()]
    return "\n".join(Atspi.Text.get_text(field, 0, -1) for field in fields)


@test
def an_engine_without_torrents_says_so(case):
    case.real_engine()
    view = case.view
    (case.session.home / "a.torrent").write_bytes(TORRENT)
    try:
        case.engine.call("torrent.inspect", torrent=base64.b64encode(TORRENT).decode())
        return
    except RuntimeError as error:
        assert "unknown" in str(error), error
    view.key("ctrl+n")
    view.type(MAGNET)
    view.find("This version of the download engine cannot do that yet")
    view.click("Add", "button")
    wait_for(lambda: view.is_there("Add", "button"), "the answer")
    assert view.is_there("Add Download", "dialog")
    assert not case.engine.downloads()


@test
def files_of_a_running_torrent_can_be_chosen(case):
    case.fake_engine("everyday")
    view = case.view
    case.session.resize(1200, 960)
    view.click("Big Buck Bunny", "list item")
    view.find("6 of 7 files")
    torrent = case.engine.downloads()["Big Buck Bunny"]["id"]
    selected = lambda: [
        file["selected"] for file in case.engine.call("download.details", id=torrent)["torrent"]["files"]
    ]
    assert selected().count(False) == 1
    view.click("Subtitles", "check box")
    wait_for(lambda: selected().count(False) == 3, "the choice")


@test
def the_engine_comes_back(case):
    case.real_engine()
    case.add("/slow.bin", speed_limit=100_000)
    case.row("slow.bin")
    case.session.stop_engine()
    view = case.view
    view.find("The download engine was stopped")
    view.click("Start Again", "button")
    wait_for(lambda: case.session.is_answering(), "the start of the engine")
    wait_for(lambda: not view.is_there("Start Again", "button"), "the end of the message")
    case.row("slow.bin")


@test
def the_hint_for_browsers_goes_away_by_itself(case):
    case.real_engine()
    view = case.view
    hint = "Take over downloads from your browser"
    view.key("ctrl+n")
    view.type(case.server + "/small.bin")
    view.key("Return")
    case.row("small.bin")
    view.find(hint)
    # Another program adds something, as the extension does.
    case.add("/empty.bin")
    view.is_gone(hint)
    case.session.close_app()
    case.session.start_app()
    case.row("empty.bin")
    assert not view.is_there(hint)


@test
def settings_arrive_at_the_engine(case):
    case.real_engine()
    view = case.view
    view.key("ctrl+comma")
    view.click("Torrents", "list item")
    view.click("Ask the Router to Let Others In", "label")
    wait_for(lambda: case.engine.call("settings.get")["torrent_upnp"], "the setting")
    view.click("Network", "list item")
    view.click("Use Mirrors", "label")
    wait_for(lambda: not case.engine.call("settings.get")["use_mirrors"], "the setting")
    assert "https://gh-proxy.com" in text_of(view), text_of(view)


@test
def everything_has_a_name(case):
    """Whatever has the focus or can be used tells a screen reader what it is."""
    case.fake_engine("everyday")
    view = case.view
    case.session.resize(1300, 960)
    case.row("Big Buck Bunny")
    problems = {}

    def check(place):
        time.sleep(0.5)
        if nameless := view.nameless():
            problems[place] = nameless

    check("list")
    view.click("Big Buck Bunny", "list item")
    view.find("Peers")
    check("details")
    view.click("Invoice archive.zip", "list item")
    check("details of a failed download")
    view.key("ctrl+t")
    check("statistics")
    view.key("Escape")
    view.click("Select Several", "button")
    check("selection")
    view.key("Escape", "ctrl+n")
    view.type("https://a.test/1")
    view.click("More Options")
    check("adding")
    view.key("Escape", "ctrl+comma")
    for group in ("General", "Downloads", "Speed and Times", "Videos", "Network", "Torrents"):
        view.click(group, "list item")
        check(f"settings, {group}")
    view.click("General", "list item")
    view.click("Categories", "list item")
    check("categories")
    view.key("Escape", "Escape", "F10")
    view.click("Links on a Page…")
    view.type("https://a.test/files")
    view.key("Return")
    view.find("None of 60 links chosen")
    check("links on a page")
    view.key("Escape", "ctrl+n")
    view.type("https://www.youtube.com/watch?v=1&list=demo")
    view.find("24 videos chosen")
    check("adding a playlist")
    assert not problems, "\n".join(f"{place}: {name}" for place, names in problems.items() for name in names)


@test
def tab_reaches_everything(case):
    case.fake_engine("everyday")
    view = case.view
    case.session.resize(1000, 800)
    case.row("Big Buck Bunny")
    reached = set()
    for _ in range(24):
        view.input.key("Tab")
        time.sleep(0.08)
        if focused := view.focused():
            reached.add(focused.get_name())
    for name in ["Add Download", "Search", "Statistics", "Main Menu", "All downloads: ", "All", "Kind of file: ", "Pause",
                 "More Actions"]:
        assert any((other or "").startswith(name) for other in reached), f"{name} is not among {reached}"


@test
def extremes_do_no_harm(case):
    case.fake_engine("extreme")
    view = case.view
    for size in ((360, 640), (1500, 960)):
        case.session.resize(*size)
        view.find("The queue needs ")
        view.click("everything", "list item")
        view.find("Speed: ", "image")
        view.key("Escape")
        view.click("An extraordinarily", "list item")
        view.find("Map of the file: ", "image")
        view.key("Escape")


@test
def five_hundred_downloads(case):
    case.fake_engine("many")
    view = case.view
    case.row("download 500.iso")
    view.key("ctrl+a")
    view.find("500 Selected")
    view.key("Escape", "ctrl+f")
    view.type("download 123")
    case.row("download 123.pdf")
    assert len(view.find_all("download ", "list item")) == 1
    started = time.monotonic()
    view.key("Escape")
    view.click("Main Menu")
    view.click("Clear Finished")
    view.find("383 downloads removed", seconds=4)
    assert time.monotonic() - started < 8


# What ends up in the log of the app is a mistake, except for what other programs cause.
HARMLESS = re.compile(r"Vulkan|EGL|MESA|dconf|gvfs|Unable to acquire session bus|Locale not supported")


def run_one(name):
    session = Session()
    try:
        session.start()
        TESTS[name](Case(session))
        messages = [
            line
            for line in session.app_log.read_text(errors="replace").splitlines()
            if ("WARNING" in line or "CRITICAL" in line or "panicked" in line) and not HARMLESS.search(line)
        ]
        assert not messages, "\n".join(messages)
        session.close_app()
        return True
    except Exception:
        traceback.print_exc()
        print("--- app\n" + session.app_log.read_text(errors="replace")[-2000:] if session.app_log.exists() else "")
        return False
    finally:
        try:
            session.stop()
        except Exception as error:
            print(error)


def run_all(names, jobs):
    def run(name):
        started = time.monotonic()
        result = subprocess.run(
            [sys.executable, __file__, "--one", name], capture_output=True, text=True, timeout=120
        )
        return name, result, time.monotonic() - started

    failed = 0
    with ThreadPoolExecutor(jobs) as pool:
        for name, result, seconds in pool.map(run, names):
            passed = result.returncode == 0
            failed += not passed
            print(f"{'ok    ' if passed else 'FAILED'} {name.replace('_', ' ')} ({seconds:.1f} s)", flush=True)
            if not passed:
                print("    " + (result.stdout + result.stderr).strip().replace("\n", "\n    "))
    print(f"{len(names) - failed} passed, {failed} failed")
    return failed == 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("names", nargs="*", metavar="NAME")
    parser.add_argument("--one", choices=TESTS, help=argparse.SUPPRESS)
    parser.add_argument("--jobs", type=int, default=3)
    parser.add_argument("--screenshots", type=Path, metavar="DIRECTORY")
    arguments = parser.parse_args()
    if arguments.one:
        return run_one(arguments.one)
    if arguments.screenshots:
        from screenshots import take

        return take(arguments.screenshots)
    unknown = [name for name in arguments.names if name not in TESTS]
    if unknown:
        parser.error(f"no such test: {', '.join(unknown)}")
    return run_all(arguments.names or list(TESTS), arguments.jobs)


if __name__ == "__main__":
    sys.exit(0 if main() else 1)
