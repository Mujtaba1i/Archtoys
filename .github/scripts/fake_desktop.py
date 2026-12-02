#!/usr/bin/env python3
"""A stand-in desktop on the session bus (CI, v0.9.4), for the end-to-end
checks of Awake and Image Resizer: the portal's Inhibit (staying awake) and
desktop notifications. It does nothing but write down each call, one JSON
line each, to the file given:

    python3 fake_desktop.py LOG

    {"call": "Inhibit", "flags": 12, "handle": "/org/.../request/..."}
    {"call": "Close", "handle": "/org/.../request/..."}
    {"call": "Notify", "summary": "...", "body": "..."}

It prints "ready" once it owns both names."""
import json
import sys

from gi.repository import Gio, GLib

LOG = sys.argv[1]
PORTAL, NOTIFY = "org.freedesktop.portal.Desktop", "org.freedesktop.Notifications"
INHIBIT_XML = """<node><interface name="org.freedesktop.portal.Inhibit">
  <method name="Inhibit"><arg type="s" direction="in"/><arg type="u" direction="in"/>
    <arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
</interface></node>"""
REQUEST_XML = """<node><interface name="org.freedesktop.portal.Request"><method name="Close"/></interface></node>"""
NOTIFY_XML = """<node><interface name="org.freedesktop.Notifications">
  <method name="Notify"><arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/>
    <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/>
    <arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="out"/></method>
  <method name="GetCapabilities"><arg type="as" direction="out"/></method>
  <method name="GetServerInformation"><arg type="s" direction="out"/><arg type="s" direction="out"/>
    <arg type="s" direction="out"/><arg type="s" direction="out"/></method>
</interface></node>"""

bus = Gio.bus_get_sync(Gio.BusType.SESSION)
requests = 0


def log(**entry):
    with open(LOG, "a") as f:
        f.write(json.dumps(entry) + "\n")


def on_request(conn, sender, path, iface, method, params, invocation):
    log(call="Close", handle=path)
    invocation.return_value(None)


def on_inhibit(conn, sender, path, iface, method, params, invocation):
    global requests
    requests += 1
    _window, flags, options = params.unpack()
    token = options.get("handle_token", f"t{requests}")
    handle = f"/org/freedesktop/portal/desktop/request/{sender[1:].replace('.', '_')}/{token}"
    conn.register_object(handle, Gio.DBusNodeInfo.new_for_xml(REQUEST_XML).interfaces[0], on_request)
    log(call="Inhibit", flags=flags, handle=handle)
    invocation.return_value(GLib.Variant("(o)", (handle,)))


def on_notify(conn, sender, path, iface, method, params, invocation):
    if method == "Notify":
        args = params.unpack()
        log(call="Notify", summary=args[3], body=args[4])
        invocation.return_value(GLib.Variant("(u)", (1,)))
    elif method == "GetCapabilities":
        invocation.return_value(GLib.Variant("(as)", (["body"],)))
    else:
        invocation.return_value(GLib.Variant("(ssss)", ("fake", "archtoys-ci", "1", "1.2")))


bus.register_object("/org/freedesktop/portal/desktop", Gio.DBusNodeInfo.new_for_xml(INHIBIT_XML).interfaces[0], on_inhibit)
bus.register_object("/org/freedesktop/Notifications", Gio.DBusNodeInfo.new_for_xml(NOTIFY_XML).interfaces[0], on_notify)
for name in (PORTAL, NOTIFY):
    reply = bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
                          GLib.Variant("(su)", (name, 4)), GLib.VariantType("(u)"), Gio.DBusCallFlags.NONE, 3000, None)
    if reply.unpack()[0] != 1:  # not the primary owner: a real desktop has it
        print(f"busy: {name}", flush=True)
        sys.exit(1)
print("ready", flush=True)
GLib.MainLoop().run()
