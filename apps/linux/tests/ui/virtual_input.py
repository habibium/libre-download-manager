"""A pointer and a keyboard for a headless compositor, over the bare Wayland protocol.

Both stay connected, so that hovering and focus work as with real devices.
"""

import array
import os
import socket
import struct
import subprocess
import tempfile
import time

KEYS = {
    "Escape": 1, "minus": 12, "equal": 13, "BackSpace": 14, "Tab": 15, "Return": 28, "comma": 51,
    "space": 57, "F10": 68, "Home": 102, "Up": 103, "Page_Up": 104, "Left": 105, "Right": 106, "End": 107,
    "Down": 108, "Page_Down": 109, "Delete": 111, "Menu": 127, "slash": 53, "period": 52, "semicolon": 39,
    "bracketleft": 26, "bracketright": 27, "F2": 60,
}
KEYS.update({c: 2 + i for i, c in enumerate("1234567890")})
KEYS.update({c: 16 + i for i, c in enumerate("qwertyuiop")})
KEYS.update({c: 30 + i for i, c in enumerate("asdfghjkl")})
KEYS.update({c: 44 + i for i, c in enumerate("zxcvbnm")})
MODIFIERS = {"shift": (42, 1), "ctrl": (29, 4), "alt": (56, 8)}
SYMBOLS = {
    " ": "space", ",": "comma", ".": "period", "/": "slash", "-": "minus", "=": "equal", ";": "semicolon",
    ":": "shift+semicolon", "?": "shift+slash", "&": "shift+7", "+": "shift+equal", "#": "shift+3",
    "%": "shift+5", "_": "shift+minus", "\n": "Return", "[": "bracketleft", "]": "bracketright", "{": "shift+bracketleft", "}": "shift+bracketright", "@": "shift+2",
}
BUTTONS = {"left": 0x110, "right": 0x111}


def _string(text):
    data = text.encode() + b"\0"
    return struct.pack("I", len(data)) + data + b"\0" * (-len(data) % 4)


class VirtualInput:
    def __init__(self, display, width, height):
        self.size = (width, height)
        self.position = (0, 0)
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.connect(display)
        self.next_id = 2
        registry = self._new_id()
        self._send(1, 1, struct.pack("I", registry))
        found = self._globals(registry)
        self.seat = self._bind(registry, found, "wl_seat", 1)
        pointers = self._bind(registry, found, "zwlr_virtual_pointer_manager_v1", 1)
        keyboards = self._bind(registry, found, "zwp_virtual_keyboard_manager_v1", 1)
        self.pointer = self._new_id()
        self._send(pointers, 0, struct.pack("II", self.seat, self.pointer))
        self.keyboard = self._new_id()
        self._send(keyboards, 0, struct.pack("II", self.seat, self.keyboard))
        self._send_keymap()
        self.modifiers = 0

    def _new_id(self):
        self.next_id += 1
        return self.next_id - 1

    def _send(self, target, opcode, body=b"", fd=None):
        message = struct.pack("II", target, (len(body) + 8) << 16 | opcode) + body
        rights = [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", [fd]))] if fd is not None else []
        self.socket.sendmsg([message], rights)

    def _globals(self, registry):
        done = self._new_id()
        self._send(1, 0, struct.pack("I", done))
        found, data = {}, b""
        while True:
            data += self.socket.recv(65536)
            while len(data) >= 8:
                target, word = struct.unpack_from("II", data)
                length = word >> 16
                if len(data) < length:
                    break
                body, data = data[8:length], data[length:]
                if target == registry:
                    name, size = struct.unpack_from("II", body)
                    found[body[8 : 8 + size - 1].decode()] = name
                elif target == done:
                    return found

    def _bind(self, registry, found, interface, version):
        new = self._new_id()
        body = struct.pack("I", found[interface]) + _string(interface) + struct.pack("II", version, new)
        self._send(registry, 0, body)
        return new

    def _send_keymap(self):
        keymap = subprocess.run(
            ["xkbcli", "compile-keymap", "--layout", "us"], capture_output=True, check=True
        ).stdout + b"\0"
        with tempfile.TemporaryFile() as file:
            file.write(keymap)
            file.flush()
            self._send(self.keyboard, 0, struct.pack("II", 1, len(keymap)), fd=file.fileno())

    @staticmethod
    def _time():
        return time.monotonic_ns() // 1_000_000 & 0xFFFFFFFF

    def move(self, x, y):
        self.position = (x, y)
        body = struct.pack("IIIII", self._time(), max(0, int(x)), max(0, int(y)), *self.size)
        self._send(self.pointer, 1, body)
        self._send(self.pointer, 4)

    def click(self, x=None, y=None, button="left", times=1):
        if x is not None:
            self.move(x, y)
            time.sleep(0.05)
        for _ in range(times):
            for state in (1, 0):
                self._send(self.pointer, 2, struct.pack("III", self._time(), BUTTONS[button], state))
                self._send(self.pointer, 4)
                time.sleep(0.03)

    def scroll(self, distance):
        self._send(self.pointer, 3, struct.pack("IIi", self._time(), 0, int(distance * 256)))
        self._send(self.pointer, 4)

    def key(self, combination):
        *modifiers, key = combination.split("+")
        code = KEYS[key]
        mask = 0
        for name in modifiers:
            self._key(MODIFIERS[name][0], 1)
            mask |= MODIFIERS[name][1]
            self._modify(mask)
        self._key(code, 1)
        self._key(code, 0)
        for name in reversed(modifiers):
            mask &= ~MODIFIERS[name][1]
            self._key(MODIFIERS[name][0], 0)
            self._modify(mask)

    def _key(self, code, state):
        self._send(self.keyboard, 1, struct.pack("III", self._time(), code, state))
        time.sleep(0.005)

    def _modify(self, mask):
        self._send(self.keyboard, 2, struct.pack("IIII", mask, 0, 0, 0))
        time.sleep(0.005)

    def hold(self, modifier, down):
        code, mask = MODIFIERS[modifier]
        self._key(code, int(down))
        self._modify(mask if down else 0)

    def type(self, text):
        for character in text:
            if character in SYMBOLS:
                self.key(SYMBOLS[character])
            elif character.isupper():
                self.key("shift+" + character.lower())
            else:
                self.key(character)


if __name__ == "__main__":
    # A device that lives longer than one command: reads "method argument…" from a FIFO.
    import sys

    display = os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"])
    device = VirtualInput(display, int(sys.argv[2]), int(sys.argv[3]))
    while True:
        with open(sys.argv[1]) as commands:
            for line in commands:
                method, _, rest = line.rstrip("\n").partition(" ")
                if method == "type":
                    device.type(rest)
                elif method == "hold":
                    name, state = rest.split()
                    device.hold(name, state == "1")
                elif method == "key":
                    device.key(rest)
                elif method == "scroll":
                    device.scroll(float(rest))
                else:
                    x, y, *more = rest.split()
                    getattr(device, method)(float(x), float(y), *more)
