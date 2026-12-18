#!/usr/bin/env python3
"""Emails the release benchmark's warnings (benchmark.yml, v1.1.0; in package-check.yml from v0.9.4) from
the account in the MAIL_USERNAME and MAIL_PASSWORD secrets (an app password),
to that same address. MAIL_SERVER is "host:port" (default smtp.gmail.com:465,
SSL). Never fails the run: a mail that can't be sent is only printed.

    python3 bench_mail.py WARNINGS_FILE TABLE_FILE
"""
import os
import smtplib
import ssl
import sys
from email.message import EmailMessage


def message(user, warnings, table, run_url, tag):
    msg = EmailMessage()
    msg["Subject"] = f"Archtoys {tag}: the benchmark warns"
    msg["From"] = msg["To"] = user
    msg.set_content("\n".join([
        f"The benchmark of {tag} against the release before it warns:", "",
        *[f"- {w}" for w in warnings], "", table, "", f"The run: {run_url}",
    ]))
    return msg


def main():
    user, password = os.environ["MAIL_USERNAME"], os.environ["MAIL_PASSWORD"]
    host, _, port = (os.environ.get("MAIL_SERVER") or "smtp.gmail.com:465").partition(":")
    with open(sys.argv[1]) as f:
        warnings = [w for w in f.read().splitlines() if w.strip()]
    with open(sys.argv[2]) as f:
        table = f.read()
    if not warnings:
        return 0
    msg = message(user, warnings, table, os.environ.get("RUN_URL", ""), os.environ.get("TAG", "the release"))
    try:
        with smtplib.SMTP_SSL(host, int(port or 465), context=ssl.create_default_context(), timeout=30) as smtp:
            smtp.login(user, password)
            smtp.send_message(msg)
        print(f"emailed {len(warnings)} warning(s)")
    except (OSError, smtplib.SMTPException) as err:
        print(f"couldn't send the email: {err}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
