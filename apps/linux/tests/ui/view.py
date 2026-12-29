"""Sees the app as a screen reader does and works with it as a user does."""

import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402

from session import wait_for  # noqa: E402

# Roles of things that do something. Without a name nobody can know what.
ACTIVE_ROLES = {"button", "toggle button", "check box", "text", "spin button", "combo box", "slider", "page tab",
                "menu item", "check menu item", "radio menu item", "switch", "radio button", "image"}


class View:
    def __init__(self, session):
        self.session = session
        self.input = session.input

    def application(self):
        desktop = Atspi.get_desktop(0)
        for index in range(desktop.get_child_count()):
            child = desktop.get_child_at_index(index)
            if child and child.get_name() == "ldm-gtk":
                return child
        return None

    def everything(self, of=None):
        """All that is visible. Things may vanish while this looks at them."""
        found = []

        def visit(node):
            try:
                if not node.get_state_set().contains(Atspi.StateType.SHOWING) and node.get_parent() is None:
                    return
                found.append(node)
                for index in range(node.get_child_count()):
                    child = node.get_child_at_index(index)
                    if child:
                        visit(child)
            except GLib.Error:
                pass

        start = of or self.application()
        if start:
            visit(start)
        return [node for node in found if self.is_visible(node)]

    @staticmethod
    def is_visible(node):
        try:
            states = node.get_state_set()
            return states.contains(Atspi.StateType.SHOWING) and states.contains(Atspi.StateType.VISIBLE)
        except GLib.Error:
            return False

    def find_all(self, name=None, role=None):
        def matches(node):
            try:
                return (role is None or node.get_role_name() == role) and (
                    name is None or (node.get_name() or "").startswith(name)
                )
            except GLib.Error:
                return False

        found = [node for node in self.everything() if matches(node)]
        exact = [node for node in found if node.get_name() == name]
        return exact or found

    def find(self, name=None, role=None, seconds=6):
        return wait_for(lambda: self.find_all(name, role), f"{role or 'something'} “{name}”", seconds)[0]

    def is_there(self, name=None, role=None):
        return bool(self.find_all(name, role))

    def is_gone(self, name=None, role=None, seconds=6):
        return wait_for(lambda: not self.find_all(name, role), f"the end of “{name}”", seconds)

    def names(self, role):
        return [node.get_name() for node in self.find_all(role=role)]

    def middle(self, node):
        area = node.get_component_iface().get_extents(Atspi.CoordType.WINDOW)
        window = self.session.window()["rect"]
        return window["x"] + area.x + area.width / 2, window["y"] + area.y + area.height / 2

    def click(self, name, role=None, button="left"):
        node = self.find(name, role)
        # Until it has come to rest.
        time.sleep(0.3)
        self.scroll_to(node)
        if node.get_role_name() == "button" and button == "left" and node.get_n_actions():
            # As screen readers do: GTK tells positions of buttons that are off by their padding.
            node.do_action(0)
        else:
            # A tooltip from where the pointer was may still cover this. It goes away when the pointer moves.
            self.input.move(*self.middle(node))
            time.sleep(0.2)
            self.input.click(*self.middle(node), button)
        time.sleep(0.4)

    def room_of(self, node):
        """Top and bottom of what scrolls around `node`, or of the window."""
        window = self.session.window()["rect"]
        room = (window["y"] + 60, window["y"] + window["height"] - 40)
        parent = node.get_parent()
        while parent and parent.get_role_name() != "scroll pane":
            parent = parent.get_parent()
        if not parent:
            return room
        area = parent.get_component_iface().get_extents(Atspi.CoordType.WINDOW)
        top, bottom = window["y"] + area.y, window["y"] + area.y + area.height
        return max(room[0], top + 12), min(room[1], bottom - 12)

    def scroll_to(self, node):
        """Turns the wheel until `node` is on the screen."""
        for _ in range(60):
            x, y = self.middle(node)
            top, bottom = self.room_of(node)
            if top < y < bottom or bottom - top < 100:
                return
            self.input.move(x, (top + bottom) / 2)
            self.input.scroll(15 if y > top else -15)
            time.sleep(0.12)
            if self.middle(node) == (x, y):
                return  # In a bar that does not move.

    def key(self, *combinations):
        for combination in combinations:
            self.input.key(combination)
            time.sleep(0.25)

    def type(self, text):
        self.input.type(text)
        time.sleep(0.3)

    def focused(self):
        """The innermost thing that has the keyboard."""
        focused = [
            node for node in self.everything() if node.get_state_set().contains(Atspi.StateType.FOCUSED)
        ]
        return focused[-1] if focused else None

    def nameless(self):
        """Things that a screen reader could only call "button"."""
        def is_nameless(node):
            try:
                return node.get_role_name() in ACTIVE_ROLES and not node.get_name() and self.can_act(node)
            except GLib.Error:
                return False

        return [self.path(node) for node in self.everything() if is_nameless(node)]

    @staticmethod
    def can_act(node):
        return node.get_state_set().contains(Atspi.StateType.FOCUSABLE)

    @staticmethod
    def path(node):
        parts = []
        while node and len(parts) < 7:
            parts.append(f"{node.get_role_name()} “{node.get_name() or ''}”")
            node = node.get_parent()
        return " < ".join(parts)
