#!/usr/bin/env python3
"""Holds text on the clipboard of one X display, as a person's copy does.

Reads the text (UTF-8) from stdin, offers it as the CLIPBOARD selection of
$DISPLAY, prints "ready" once it does, and serves it until stopped (SIGTERM),
so the app can paste it with ctrl-v. No other program's clipboard is touched:
the display is the run's own virtual one.
"""
import signal
import sys

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
from gi.repository import Gdk, GLib, Gtk  # noqa: E402

text = sys.stdin.buffer.read().decode("utf-8")
clipboard = Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
clipboard.set_text(text, -1)


def announce():
    print("ready", flush=True)
    return False


GLib.idle_add(announce)
signal.signal(signal.SIGTERM, lambda *_: Gtk.main_quit())
GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, signal.SIGTERM, Gtk.main_quit)
Gtk.main()
