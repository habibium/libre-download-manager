"""An isolated desktop session without a screen: compositor, D-Bus, accessibility, folders, engine.

Nothing in here touches the session, the settings or the downloads of the user.
"""

import json
import os
import shutil
import signal
import socket
import subprocess
import tempfile
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
SCREEN = (1600, 1000)
SWAY_CONFIG = """
output HEADLESS-1 mode {}x{}@60Hz position 0 0
output HEADLESS-1 bg #7a8a99 solid_color
default_border none
default_floating_border none
for_window [app_id=".*"] floating enable, move position 20 20
focus_follows_mouse no
seat * hide_cursor 0
"""
ACCESSIBILITY_BUS = "/usr/share/defaults/at-spi2/accessibility.conf"


def wait_for(check, what, seconds=10):
    # Others may be busy on this computer as well.
    seconds *= max(1, os.getloadavg()[0] / os.cpu_count())
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        result = check()
        if result:
            return result
        time.sleep(0.05)
    raise AssertionError(f"{what} did not happen within {seconds:.0f} s")


class Engine:
    """The local API, as in docs/protocol.md."""

    def __init__(self, path):
        self.path = str(path)

    def call(self, method, **params):
        with socket.socket(socket.AF_UNIX) as connection:
            connection.settimeout(10)
            connection.connect(self.path)
            request = {"jsonrpc": "2.0", "id": 1, "method": method, "params": params}
            connection.sendall(json.dumps(request).encode() + b"\n")
            answer = json.loads(connection.makefile().readline())
        if "error" in answer:
            raise RuntimeError(answer["error"]["message"])
        return answer["result"]

    def downloads(self):
        return {info["filename"]: info for info in self.call("download.list")}

    def state(self, name):
        return self.downloads().get(name, {}).get("state")


class Session:
    def __init__(self, programs=ROOT / "target/debug"):
        self.programs = Path(programs)
        # Socket paths have to be short.
        self.folder = Path(tempfile.mkdtemp(prefix="ldm-ui-"))
        self.home = self.folder / "home"
        self.run = self.folder / "run"
        self.downloads = self.home / "Downloads"
        for folder in (self.downloads, self.run, self.home / ".config"):
            folder.mkdir(parents=True)
        self.run.chmod(0o700)
        self.processes = []
        keep = {name: value for name, value in os.environ.items() if name in ("PATH", "LANG", "TZ")}
        self.environment = keep | {
            "HOME": str(self.home),
            "XDG_RUNTIME_DIR": str(self.run),
            "XDG_CONFIG_HOME": str(self.home / ".config"),
            "XDG_DATA_HOME": str(self.home / ".local/share"),
            "XDG_STATE_HOME": str(self.home / ".local/state"),
            "XDG_CACHE_HOME": str(self.home / ".cache"),
            "GSETTINGS_BACKEND": "memory",
            "ADW_DISABLE_PORTAL": "1",
            "GDK_DEBUG": "no-portals",
            # Its mount would stay behind.
            "GVFS_DISABLE_FUSE": "1",
            "DBUS_SESSION_BUS_ADDRESS": f"unix:path={self.run}/bus",
            "AT_SPI_BUS_ADDRESS": f"unix:path={self.run}/a11y",
            "SWAYSOCK": str(self.run / "sway"),
            "WAYLAND_DISPLAY": "wayland-1",
            "LDM_STATE_DIR": str(self.folder / "state"),
            "LDM_SOCKET": str(self.run / "engine"),
            "LDM_DAEMON": str(self.programs / "ldmd"),
        }
        self.engine = Engine(self.run / "engine")
        self.app = None
        self.app_log = self.folder / "app.log"

    # Compositor

    def start(self):
        config = self.folder / "sway.conf"
        config.write_text(SWAY_CONFIG.format(*SCREEN))
        bus = self.environment["DBUS_SESSION_BUS_ADDRESS"]
        self.spawn(["dbus-daemon", "--session", f"--address={bus}", "--nofork"], "bus")
        bus = self.environment["AT_SPI_BUS_ADDRESS"]
        self.spawn(["dbus-daemon", f"--config-file={ACCESSIBILITY_BUS}", f"--address={bus}", "--nofork"], "a11y")
        sway = self.sway_environment() | {
            "WLR_BACKENDS": "headless",
            "WLR_RENDERER": "pixman",
            "WLR_LIBINPUT_NO_DEVICES": "1",
        }
        del sway["WAYLAND_DISPLAY"]
        self.spawn([os.environ.get("SWAY", "sway"), "-c", str(config)], "sway", sway)
        wait_for((self.run / "wayland-1").exists, "the start of sway")
        # libatspi reads the address from the environment of this process.
        os.environ.update(self.environment)
        from virtual_input import VirtualInput

        self.input = VirtualInput(str(self.run / "wayland-1"), *SCREEN)
        return self

    def sway_environment(self):
        """`SWAY` may be an unpacked package with libraries of its own next to it."""
        library = os.environ.get("SWAY_LIBRARY_PATH")
        return self.environment | ({"LD_LIBRARY_PATH": library} if library else {})

    def sway(self, *command):
        program = os.environ.get("SWAY", "sway") + "msg"
        result = subprocess.run(
            [program, "-s", self.environment["SWAYSOCK"], *command],
            env=self.sway_environment(),
            capture_output=True,
            text=True,
        )
        return result.stdout

    def spawn(self, command, name, environment=None):
        log = open(self.folder / f"{name}.log", "wb")
        process = subprocess.Popen(
            command, env=environment or self.environment, stdout=log, stderr=log, start_new_session=True
        )
        self.processes.append(process)
        return process

    def stop(self):
        self.close_app()
        # It has a session of its own, and unfinished downloads would keep it alive.
        self.stop_engine()
        for process in reversed(self.processes):
            process.terminate()
        for process in self.processes:
            try:
                process.wait(5)
            except subprocess.TimeoutExpired:
                process.kill()
        shutil.rmtree(self.folder, ignore_errors=True)

    # Programs

    def start_app(self, *arguments, **environment):
        self.app_log.write_bytes(b"")
        with open(self.app_log, "ab") as log:
            self.app = subprocess.Popen(
                [self.programs / "ldm-gtk", *arguments],
                env=self.environment | environment,
                stdout=log,
                stderr=log,
                cwd=self.home,
            )
        wait_for(self.window, "the window")
        return self.app

    def close_app(self):
        """Like the user does, so that the app can do what it does at the end."""
        if self.app and self.app.poll() is None:
            # The first time only closes a dialog, if there is one.
            for _ in range(3):
                self.sway("[app_id=.*] kill")
                try:
                    self.app.wait(3)
                    break
                except subprocess.TimeoutExpired:
                    pass
            else:
                self.app.send_signal(signal.SIGKILL)
                raise AssertionError("the app did not exit")
        self.app = None

    def start_fake_engine(self, scene):
        fake = self.spawn([self.programs / "ldm-demo", scene], "fake")
        wait_for(lambda: self.is_answering(), "the start of the fake engine")
        return fake

    def start_server(self, port=0):
        """Returns the address of the test server."""
        if not port:
            with socket.socket() as free:
                free.bind(("127.0.0.1", 0))
                port = free.getsockname()[1]
        self.spawn([self.programs / "ldm-testserver", "--port", str(port)], "server")

        def has_files():
            """It listens before it has them."""
            try:
                with urllib.request.urlopen(f"http://127.0.0.1:{port}/small.bin", timeout=2) as answer:
                    return answer.status == 200
            except OSError:
                return False

        wait_for(has_files, "the start of the test server")
        return f"http://127.0.0.1:{port}"

    def is_answering(self):
        try:
            return self.engine.call("engine.info")
        except OSError:
            return None

    def stop_engine(self):
        try:
            self.engine.call("engine.shutdown")
        except (OSError, ValueError):
            pass

    # Window

    def window(self):
        def find(node):
            if node.get("app_id"):
                return node
            children = node.get("nodes", []) + node.get("floating_nodes", [])
            return next(filter(None, map(find, children)), None)

        tree = self.sway("-t", "get_tree")
        return find(json.loads(tree)) if tree else None

    def resize(self, width, height):
        self.sway(f"[app_id=.*] resize set {width} {height}, move position 20 20")
        wait_for(lambda: self.window()["rect"]["width"] == width, "the new size")
        time.sleep(0.4)

    def screenshot(self, path):
        area = self.window()["rect"]
        x, y = max(0, area["x"] - 20), max(0, area["y"] - 20)
        width = min(SCREEN[0] - x, area["width"] + 40)
        height = min(SCREEN[1] - y, area["height"] + 40)
        subprocess.run(["grim", "-g", f"{x},{y} {width}x{height}", str(path)], env=self.environment, check=True)
