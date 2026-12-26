"""Pictures of every view with made-up downloads: light and dark, narrow and wide, large text, extremes."""

import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import subprocess
import sys

DARK = {"ADW_DEBUG_COLOR_SCHEME": "prefer-dark"}
CONTRAST = {"ADW_DEBUG_HIGH_CONTRAST": "1", "ADW_DEBUG_ACCENT_COLOR": "green"}
WIDE, PHONE = (1240, 900), (360, 720)
MAGNET = "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c&dn=Big+Buck+Bunny"


def open_details(name):
    return lambda view: (view.click(name, "list item"), time.sleep(1.5))


def scrolled(name, distance):
    def show(view):
        open_details(name)(view)
        window = view.session.window()["rect"]
        view.input.move(window["x"] + window["width"] * 0.75, window["y"] + window["height"] * 0.6)
        for _ in range(distance):
            view.input.scroll(15)
            time.sleep(0.05)
        time.sleep(0.6)

    return show


def statistics(view):
    view.key("ctrl+t")
    time.sleep(1.5)


def point_at(prepare, chart, x=0.6):
    def show(view):
        prepare(view)
        area_x, area_y = view.middle(view.find(chart, "image"))
        view.input.move(area_x + 60 * (x - 0.5) * 10, area_y)
        time.sleep(0.4)

    return show


def add_magnet(view):
    view.key("ctrl+n")
    view.type(MAGNET)
    view.find("7 files")
    time.sleep(0.6)


def adding(text, then=lambda view: None):
    def show(view):
        view.key("ctrl+n")
        view.type(text)
        time.sleep(2.5)
        then(view)
        time.sleep(0.6)

    return show


VIDEO = "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
PLAYLIST = "https://www.youtube.com/watch?v=1&list=demo"
MANY = "https://files.example.org/photos/[001-120].jpg https://www.youtube.com/watch?v=1 https://files.example.org/a.zip"


def add_options(view):
    view.key("ctrl+n")
    view.type("https://downloads.example.org/release.iso")
    view.click("More Options")
    view.click("Checksum (Optional)")
    view.type("9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08")


def preferences(page):
    def show(view):
        view.key("ctrl+comma")
        time.sleep(0.5)
        view.open_page(page)

    return show


def select(view):
    view.click("Select Several", "button")
    for name in ("blender", "Big Buck Bunny", "fedora"):
        view.click(name, "list item")


def remove(view):
    view.click("Invoice archive.zip", "list item")
    view.key("Delete")
    time.sleep(0.5)


def nothing(view):
    time.sleep(1)


# Name: scene, size, environment, what to do first, and the size of text.
PICTURES = {
    "list-light": ("everyday", (1000, 720), {}, nothing),
    "list-dark": ("everyday", (1000, 720), DARK, nothing),
    "list-phone": ("everyday", PHONE, {}, nothing),
    "list-phone-dark": ("everyday", PHONE, DARK, nothing),
    "list-phone-large-text": ("everyday", (360, 800), {}, nothing, 1.5),
    "details-light": ("everyday", WIDE, {}, open_details("blender")),
    "details-dark": ("everyday", WIDE, DARK, open_details("blender")),
    "details-values": ("everyday", WIDE, {}, point_at(open_details("blender"), "Speed: ")),
    "details-map-values": ("everyday", WIDE, DARK, point_at(open_details("blender"), "Map of the file: ", 0.4)),
    "details-sources": ("everyday", WIDE, {}, scrolled("blender", 30)),
    "details-torrent": ("everyday", WIDE, {}, scrolled("Big Buck Bunny", 14)),
    "details-torrent-dark": ("everyday", WIDE, DARK, scrolled("Big Buck Bunny", 14)),
    "details-phone": ("everyday", PHONE, {}, open_details("blender")),
    "details-phone-dark": ("everyday", PHONE, DARK, open_details("Big Buck Bunny")),
    "details-phone-large-text": ("everyday", (360, 800), {}, open_details("blender"), 1.5),
    "details-failed": ("failed", WIDE, {}, open_details("backup.img")),
    "details-failed-phone-dark": ("failed", PHONE, DARK, open_details("nightly")),
    "statistics-light": ("everyday", WIDE, {}, statistics),
    "statistics-dark": ("everyday", WIDE, DARK, point_at(statistics, "Downloaded each day: ")),
    "statistics-phone": ("everyday", PHONE, {}, statistics),
    "statistics-very-wide": ("everyday", (1560, 900), {}, statistics),
    "high-contrast": ("everyday", WIDE, CONTRAST, open_details("Big Buck Bunny")),
    "high-contrast-dark": ("everyday", WIDE, CONTRAST | DARK, open_details("blender")),
    "add-torrent": ("everyday", (1000, 860), {}, add_magnet),
    "add-options": ("everyday", (1000, 940), {}, add_options),
    "add-phone-dark": ("everyday", PHONE, DARK, add_magnet),
    "add-video": ("everyday", (1000, 900), {}, adding(VIDEO)),
    "add-video-phone-dark": ("everyday", PHONE, DARK, adding(VIDEO)),
    "add-playlist": ("everyday", (1000, 960), DARK, adding(PLAYLIST)),
    "add-playlist-phone": ("everyday", PHONE, {}, adding(PLAYLIST)),
    "add-programs": ("empty", (1000, 760), {}, adding(VIDEO)),
    "add-login": ("everyday", (1000, 760), {}, adding("https://video.example.org/login")),
    "add-page": ("everyday", (1000, 760), {}, adding("https://a.example.org/talk")),
    "add-many": ("everyday", (1000, 960), {}, adding(MANY, lambda view: view.click("122 links"))),
    "preferences-downloads": ("everyday", (1000, 720), {}, preferences("Downloads")),
    "preferences-mirrors": ("everyday", (1000, 720), {}, preferences("Mirrors")),
    "preferences-torrents": ("everyday", (1000, 720), DARK, preferences("Torrents")),
    "selection": ("everyday", (1000, 720), {}, select),
    "undo": ("everyday", (1000, 720), {}, remove),
    "browser-help": ("everyday", (1000, 760), {}, lambda view: view.click("Show How", "button")),
    "empty": ("empty", (1000, 680), {}, nothing),
    "empty-phone-dark": ("empty", PHONE, DARK, nothing),
    "extremes": ("extreme", WIDE, {}, open_details("An extraordinarily")),
    "extremes-phone": ("extreme", PHONE, {}, nothing),
    "extremes-torrent": ("extreme", WIDE, DARK, scrolled("everything", 14)),
    "five-hundred": ("many", (1000, 720), {}, nothing),
}


def take_one(name, folder):
    from session import Session

    scene, size, environment, prepare, *text = PICTURES[name]
    session = Session()
    try:
        session.start()
        from view import View

        if text:
            settings = session.home / ".config/gtk-4.0/settings.ini"
            settings.parent.mkdir(parents=True)
            settings.write_text(f"[Settings]\ngtk-xft-dpi={int(96 * 1024 * text[0])}\n")
        session.start_fake_engine(scene)
        session.start_app(**environment)
        session.resize(*size)
        view = View(session)
        view.find("Downloads")
        prepare(view)
        session.screenshot(folder / f"{name}.png")
        log = session.app_log.read_text(errors="replace")
        if "panicked" in log or "CRITICAL" in log:
            sys.exit(log)
    finally:
        session.stop()


def take(folder, jobs=4):
    folder.mkdir(parents=True, exist_ok=True)

    def run(name):
        result = subprocess.run(
            [sys.executable, __file__, name, folder], capture_output=True, text=True, timeout=60
        )
        print(f"{'ok    ' if result.returncode == 0 else 'FAILED'} {name}", flush=True)
        if result.returncode:
            print(result.stderr[-800:])
        return result.returncode == 0

    with ThreadPoolExecutor(jobs) as pool:
        return all(list(pool.map(run, PICTURES)))


if __name__ == "__main__":
    take_one(sys.argv[1], Path(sys.argv[2]))
