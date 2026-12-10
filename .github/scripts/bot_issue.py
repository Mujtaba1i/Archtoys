"""One issue per automation (v1.0.1): CI, the GNOME check, Adding a
supporter, the release, the package check and the COPR watcher each keep a
single issue with a fixed title. A failure comments on it (opening it again
if it was closed), the first failure ever opens it, and a pass closes it. So
the closed issues page doesn't fill up with one issue per failure.

`run` runs gh with a list of arguments and returns what it printed; each
script passes its own (with --repo where it needs it).
"""
import json


def find(run, title):
    """The automation's issue: (number, is_open), the open one first, else the
    newest closed one. None if it never failed. A plain list, not a search:
    GitHub's search index can lag by minutes."""
    out = run(["issue", "list", "--state", "all", "--limit", "200", "--json", "number,state,title"])
    try:
        items = [i for i in json.loads(out or "[]") if i.get("title") == title]
    except ValueError:
        items = []
    if not items:
        return None
    best = max(items, key=lambda i: (i["state"] == "OPEN", i["number"]))
    return best["number"], best["state"] == "OPEN"


def failed(run, title, body, again=None):
    """A failure. `again`: the comment when the issue is still open (default: the body). Says what it did."""
    found = find(run, title)
    if not found:
        return "opened " + run(["issue", "create", "--title", title, "--body", body]).strip()
    number, is_open = found
    if not is_open:
        run(["issue", "reopen", str(number)])
    run(["issue", "comment", str(number), "--body", (again or body) if is_open else body])
    return f"{'commented on' if is_open else 'reopened'} issue #{number}"


def passed(run, title, comment):
    """A pass: closes the issue if it's open. Says what it did ("" for nothing)."""
    found = find(run, title)
    if not found or not found[1]:
        return ""
    run(["issue", "close", str(found[0]), "--comment", comment])
    return f"closed issue #{found[0]}"
