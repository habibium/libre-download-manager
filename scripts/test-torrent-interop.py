#!/usr/bin/env python3
"""Exchanges torrents between our client, libtorrent and librqbit, all on 127.0.0.1.

Needs the libtorrent package and both programs:
  cargo build -p ldm-torrent --example peer
  (cd crates/ldm-torrent/interop && cargo build)
"""

import argparse
import hashlib
import json
import random
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import quote

import libtorrent as lt

ROOT = Path(__file__).resolve().parent.parent
OURS = ROOT / "target/debug/examples/peer"
RQBIT = ROOT / "crates/ldm-torrent/interop/target/debug/interop"
PATIENCE = 25
KB, MB = 1024, 1024 * 1024
FLAGS = {"v1": lt.create_torrent.v1_only, "hybrid": 0, "v2": lt.create_torrent.v2_only}

CASES = []


def case(function):
    CASES.append(function)
    return function


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def eventually(what, condition, describe=lambda: ""):
    end = time.monotonic() + PATIENCE
    while time.monotonic() < end:
        result = condition()
        if result:
            return result
        time.sleep(0.05)
    raise AssertionError(f"waited in vain for {what} {describe()}")


def tracker(peers):
    """Tells everybody about the same users. Returns its address."""
    ports = b"".join(bytes([127, 0, 0, 1]) + int(peer.rsplit(":", 1)[1]).to_bytes(2, "big") for peer in peers)
    answer = b"d8:intervali60e5:peers%d:%se" % (len(ports), ports)

    class Answer(BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-Length", str(len(answer)))
            self.end_headers()
            self.wfile.write(answer)

        def log_message(self, *_):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Answer)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_port}/announce"


class Torrent:
    """Random files, and a torrent of them made by libtorrent."""

    def __init__(self, folder, files, piece, kind="v1", name="Things"):
        self.source = folder / "source"
        self.name = name
        generator = random.Random(repr((files, piece, kind)))
        storage = lt.file_storage()
        self.hashes = {}
        for path, size in files.items():
            full = self.source / name / path if path else self.source / name
            full.parent.mkdir(parents=True, exist_ok=True)
            content = generator.randbytes(size)
            full.write_bytes(content)
            relative = str(full.relative_to(self.source))
            self.hashes[relative] = hashlib.sha256(content).hexdigest()
            storage.add_file(relative, size)
        creator = lt.create_torrent(storage, piece, flags=FLAGS[kind])
        lt.set_piece_hashes(creator, str(self.source))
        self.file = folder / "test.torrent"
        self.file.write_bytes(lt.bencode(creator.generate()))
        self.info = lt.torrent_info(str(self.file))
        self.size = sum(files.values())
        self.v1 = str(self.info.info_hashes().v1)

    def magnet(self, peers=()):
        link = f"magnet:?xt=urn:btih:{self.v1}"
        # Ours does not follow a link itself into the own network.
        return f"{link}&tr={quote(tracker(peers), safe='')}" if peers else link

    def check(self, folder):
        for path, expected in self.hashes.items():
            found = hashlib.sha256((folder / path).read_bytes()).hexdigest()
            assert found == expected, f"{path} differs"
        parts = [str(path) for path in folder.rglob("*.part")]
        assert not parts, f"left behind: {parts}"


class Libtorrent:
    name = "libtorrent"

    def __init__(self, torrent, folder, peers=(), magnet=False, settings=None, limit=0):
        self.port = free_port()
        self.folder = folder
        self.session = lt.session({
            "listen_interfaces": f"127.0.0.1:{self.port}",
            "enable_dht": False,
            "enable_lsd": False,
            "enable_upnp": False,
            "enable_natpmp": False,
            "allow_multiple_connections_per_ip": True,
            "alert_mask": 0,
            **(settings or {}),
        })
        folder.mkdir(parents=True, exist_ok=True)
        if magnet:
            parameters = lt.parse_magnet_uri(torrent.magnet())
        else:
            parameters = lt.add_torrent_params()
            parameters.ti = lt.torrent_info(str(torrent.file))
        parameters.save_path = str(folder)
        if limit:
            parameters.upload_limit = limit
        self.handle = self.session.add_torrent(parameters)
        for host, port in (peer.rsplit(":", 1) for peer in peers):
            self.handle.connect_peer((host, int(port)))

    @property
    def address(self):
        return f"127.0.0.1:{self.port}"

    def is_complete(self):
        return self.handle.status().is_seeding

    def wait(self):
        eventually("libtorrent to finish", self.is_complete)

    def sent(self):
        return self.handle.status().total_payload_upload

    def clients(self):
        return {peer.client.decode(errors="replace") for peer in self.handle.get_peer_info()}

    def close(self):
        self.session.pause()


class Process:
    """A program that prints a line of JSON from time to time, and ends with its input."""

    def __init__(self, command):
        self.last, self.lines = {}, []
        self.process = subprocess.Popen(
            command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.process.stdout:
            try:
                self.last = {**self.last, **json.loads(line)}
            except ValueError:
                pass
            self.lines.append(line)

    @property
    def address(self):
        return f"127.0.0.1:{self.port}"

    def is_complete(self):
        return self.last.get("phase") == "Complete"

    def wait(self):
        eventually(f"{self.name} to finish", self.is_complete, lambda: self.last)

    def sent(self):
        return self.last.get("sent", 0)

    def close(self):
        if self.process.poll() is None:
            self.process.stdin.close()
            self.process.wait(10)

    def kill(self):
        self.process.send_signal(signal.SIGKILL)
        self.process.wait()


class Ours(Process):
    name = "ours"

    def __init__(self, torrent, folder, peers=(), magnet=False, extra=()):
        self.port, self.folder = free_port(), folder
        folder.mkdir(parents=True, exist_ok=True)
        source = torrent.magnet(peers) if magnet else str(torrent.file)
        flags = [part for peer in peers for part in ("--peer", peer)]
        super().__init__([str(OURS), source, str(folder), "--port", str(self.port), *flags, *extra])

    def clients(self):
        return set(self.last.get("clients", []))


class Rqbit(Process):
    name = "librqbit"

    def __init__(self, torrent, folder, peers=(), magnet=False):
        self.port, self.folder = free_port(), folder
        # Unlike the others, it wants the folder of the torrent itself.
        folder.mkdir(parents=True, exist_ok=True)
        source = torrent.magnet() if magnet else str(torrent.file)
        super().__init__([str(RQBIT), source, str(folder), str(self.port), *peers])


SHAPES = {
    "one file, pieces of 16 KiB, short end": ({"": 3 * MB + 17}, 16 * KB, "v1"),
    "one file, pieces of 8 MiB, short end": ({"": 20 * MB + 1}, 8 * MB, "v1"),
    "files that share pieces": (
        {"a.bin": 5 * MB + 3, "sub/b.bin": 7, "sub/deep/c.bin": 3 * MB, "d.bin": 777_777}, 256 * KB, "v1"),
    "hundreds of tiny files": ({f"{i % 5}/{i}.txt": 100 + 37 * i for i in range(300)}, 32 * KB, "v1"),
    "hybrid": ({"a.bin": 3 * MB + 3, "b.bin": 100, "c.bin": 2 * MB}, 64 * KB, "hybrid"),
}


def transfer(giver, taker, shape, magnet=False):
    def run(folder):
        files, piece, kind = SHAPES[shape]
        torrent = Torrent(folder, files, piece, kind)
        seed = giver(torrent, torrent.source)
        seed.wait()
        user = taker(torrent, folder / "taker", [seed.address], magnet=magnet)
        user.wait()
        user.close()
        torrent.check(folder / "taker")
        seed.close()
    what = "magnet link" if magnet else shape
    run.__name__ = f"{taker.name} from {giver.name}: {what}"
    return run


for other in (Libtorrent, Rqbit):
    for shape in SHAPES:
        # librqbit cannot stop at padding files of others, but reads hybrid torrents.
        CASES.append(transfer(other, Ours, shape))
        CASES.append(transfer(Ours, other, shape))
    CASES.append(transfer(other, Ours, "files that share pieces", magnet=True))
    CASES.append(transfer(Ours, other, "files that share pieces", magnet=True))


@case
def a_mixed_swarm(folder):
    """Six users of three kinds start with one slow seed, so they have to help each other."""
    torrent = Torrent(folder, {"a.bin": 14 * MB, "b.bin": 6 * MB + 5}, 128 * KB)
    seed = Libtorrent(torrent, torrent.source, limit=3 * MB)
    seed.wait()
    users = []
    for index, kind in enumerate([Ours, Libtorrent, Rqbit, Ours, Libtorrent, Rqbit]):
        users.append(kind(torrent, folder / f"{index}", [seed.address] + [user.address for user in users]))
    for user in users:
        user.wait()
    ours = [user for user in users if isinstance(user, Ours)]
    # The reports come once a second.
    time.sleep(1.2)
    assert all(user.sent() > 0 for user in ours), f"sent {[user.sent() for user in ours]}"
    kinds = set().union(*(user.clients() for user in ours))
    assert any("libtorrent" in kind for kind in kinds) and any("rqbit" in kind for kind in kinds), kinds
    for index, user in enumerate(users):
        user.close()
        torrent.check(folder / f"{index}")
    seed.close()


@case
def resuming_after_a_stop_and_a_crash(folder):
    torrent = Torrent(folder, {"a.bin": 9 * MB, "b.bin": 9 * MB}, 256 * KB)
    seed = Libtorrent(torrent, torrent.source, limit=3 * MB)
    seed.wait()
    target = folder / "taker"
    user = Ours(torrent, target, [seed.address])
    eventually("some progress", lambda: user.last.get("downloaded", 0) > 3 * MB)
    user.close()
    user = Ours(torrent, target, [seed.address])
    eventually("the older progress", lambda: user.last.get("downloaded", 0) > 3 * MB)
    eventually("more progress", lambda: user.last.get("downloaded", 0) > 9 * MB)
    user.kill()
    user = Ours(torrent, target, [seed.address])
    user.wait()
    user.close()
    torrent.check(target)
    assert seed.sent() < 27 * MB, f"the seed has sent {seed.sent()} bytes for 18 MB"
    seed.close()


@case
def a_seed_that_serves_one_at_a_time(folder):
    """Waiting while choked, and going on when it is our turn."""
    torrent = Torrent(folder, {"": 8 * MB}, 64 * KB)
    settings = {"unchoke_slots_limit": 1, "choking_algorithm": 0, "unchoke_interval": 2, "optimistic_unchoke_interval": 2}
    seed = Libtorrent(torrent, torrent.source, settings=settings, limit=4 * MB)
    seed.wait()
    users = [Ours(torrent, folder / f"{index}", [seed.address]) for index in range(3)]
    for index, user in enumerate(users):
        user.wait()
        user.close()
        torrent.check(folder / f"{index}")
    seed.close()


@case
def more_users_than_places(folder):
    """We serve eight at a time, and everybody gets a turn."""
    torrent = Torrent(folder, {"": 6 * MB}, 64 * KB)
    seed = Ours(torrent, torrent.source)
    seed.wait()
    users = [Libtorrent(torrent, folder / f"{index}", [seed.address]) for index in range(12)]
    for index, user in enumerate(users):
        user.wait()
        torrent.check(folder / f"{index}")
        user.close()
    seed.close()


@case
def one_file_of_several(folder):
    files, piece, kind = SHAPES["files that share pieces"]
    torrent = Torrent(folder, files, piece, kind)
    seed = Libtorrent(torrent, torrent.source)
    seed.wait()
    user = Ours(torrent, folder / "taker", [seed.address], extra=["--files", "2"])
    user.wait()
    user.close()
    found = sorted(str(path.relative_to(folder / "taker")) for path in (folder / "taker").rglob("*") if path.is_file())
    found = [path for path in found if not path.endswith(".resume")]
    wanted = [path for path in torrent.hashes if torrent.info.files().file_path(2) == path]
    assert found == wanted, found
    seed.close()


@case
def version_2_only(folder):
    torrent = Torrent(folder, {"": MB}, 64 * KB, "v2")
    user = Ours(torrent, folder / "taker")
    failure = eventually("a refusal", lambda: user.last.get("failure"))
    assert "version 2" in failure and "not supported" in failure, failure
    link = lt.make_magnet_uri(torrent.info)
    torrent.magnet = lambda peers: link
    user = Ours(torrent, folder / "taker", magnet=True)
    failure = eventually("a refusal", lambda: user.last.get("failure"))
    assert "version 2" in failure, failure


@case
def users_who_insist_on_encryption(folder):
    """Not supported: they are out of reach. This only shows that nothing worse happens."""
    torrent = Torrent(folder, {"": MB}, 64 * KB)
    forced = {"in_enc_policy": 0, "out_enc_policy": 0}
    strict, open_minded = (Libtorrent(torrent, torrent.source, settings=s) for s in (forced, {}))
    strict.wait(), open_minded.wait()
    user = Ours(torrent, folder / "taker", [strict.address, open_minded.address])
    user.wait()
    user.close()
    assert strict.sent() == 0
    strict.close(), open_minded.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("only", nargs="*", help="parts of the names of the cases to run")
    parser.add_argument("--jobs", type=int, default=6)
    options = parser.parse_args()
    chosen = [c for c in CASES if not options.only or any(part in c.__name__.replace("_", " ") for part in options.only)]

    def attempt(function):
        started = time.monotonic()
        with tempfile.TemporaryDirectory(prefix="ldm-interop-", ignore_cleanup_errors=True) as folder:
            try:
                function(Path(folder))
                error = None
            except Exception as problem:  # Every case has to be heard.
                error = f"{type(problem).__name__}: {problem}"
        return function.__name__.replace("_", " "), error, time.monotonic() - started

    failed = 0
    with ThreadPoolExecutor(options.jobs) as pool:
        for name, error, seconds in pool.map(attempt, chosen):
            failed += error is not None
            print(f"{'FAILED' if error else 'ok    '} {name} ({seconds:.1f} s)" + (f"\n       {error}" if error else ""), flush=True)
    print(f"{len(chosen) - failed} of {len(chosen)} passed")
    sys.exit(failed > 0)


main()
