#!/usr/bin/env python3
# Side B's window as a screen reader hears it: the app's accessibility tree
# over AT-SPI (the app's AccessKit tree on Linux), printed as JSON lines:
# {id, role, name, description, states, x, y, w, h, path}. `id` is the
# element's id when AccessKit gives it (its "id" attribute).
#
#   python3 atspi-tree.py <app name substring>
import json
import sys

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi  # noqa: E402

WANT = sys.argv[1] if len(sys.argv) > 1 else "gentle"
STATES = ["checked", "expanded", "expandable", "selected", "focused", "enabled", "sensitive", "showing", "visible", "editable"]


def walk(node, path, depth, out, parent=-1):
    if node is None or depth > 80:
        return
    try:
        role = node.get_role_name()
        name = node.get_name() or ""
        attrs = node.get_attributes() or {}
        states = node.get_state_set()
        flags = {s: states.contains(getattr(Atspi.StateType, s.upper())) for s in STATES}
        try:
            ext = node.get_extents(Atspi.CoordType.WINDOW)
            box = [ext.x, ext.y, ext.width, ext.height]
        except Exception:
            box = [0, 0, 0, 0]
        try:
            description = node.get_description() or ""
        except Exception:
            description = ""
        ident = attrs.get("id") or attrs.get("author-id") or attrs.get("html-id") or ""
        here = path + ([ident] if ident else [])
        value = None
        try:
            text = node.get_text_iface()
            if text is not None and role in ("entry", "text", "password text", "paragraph", "document frame"):
                value = Atspi.Text.get_text(text, 0, Atspi.Text.get_character_count(text))
        except Exception:
            value = None
        if value is None:
            try:
                iface = node.get_value_iface()
                value = None if iface is None else iface.get_current_value()
            except Exception:
                value = None
        me = len(out)
        out.append({"ix": me, "parent": parent, "depth": depth, "id": ident, "role": role, "name": name, "description": description, "states": flags, "box": box, "path": here, "value": value})
        for i in range(node.get_child_count()):
            walk(node.get_child_at_index(i), here, depth + 1, out, me)
    except Exception as error:  # a node that went meanwhile
        out.append({"error": str(error)})


# `--scroll <role> <name>`: asks the first such node that lies outside the window to scroll into sight
# (a screen reader's "scroll to"), then prints the tree as usual.
SCROLL = sys.argv[2:5] if len(sys.argv) > 4 and sys.argv[2] == "--scroll" else None


def scroll_to(node, depth=0):
    if node is None or depth > 80:
        return False
    try:
        if node.get_role_name() == SCROLL[1] and (node.get_name() or "") == SCROLL[2]:
            component = node.get_component_iface()
            if component is not None:
                Atspi.Component.scroll_to(component, Atspi.ScrollType.ANYWHERE)
                return True
        for i in range(node.get_child_count()):
            if scroll_to(node.get_child_at_index(i), depth + 1):
                return True
    except Exception:
        return False
    return False


desktop = Atspi.get_desktop(0)
if SCROLL:
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if app is not None and WANT.lower() in (app.get_name() or "").lower():
            scroll_to(app)
apps = [desktop.get_child_at_index(i) for i in range(desktop.get_child_count())]
nodes = []
for app in apps:
    if app is not None and WANT.lower() in (app.get_name() or "").lower():
        walk(app, [], 0, nodes)
if not nodes:
    print(json.dumps({"apps": [a.get_name() if a else None for a in apps]}))
for node in nodes:
    print(json.dumps(node))
