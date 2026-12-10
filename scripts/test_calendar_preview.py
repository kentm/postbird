import base64
import email
import email.policy
import os
import time
import unittest
from unittest.mock import patch

from calendar_preview import preview
from gmail_imap_backend import decoded, encoded, payload


def source(lines, mime="text/calendar"):
    calendar = "\r\n".join(["BEGIN:VCALENDAR", "VERSION:2.0", *lines, "END:VCALENDAR", ""])
    return {"data": encoded(calendar.encode()), "content_type": mime}


class CalendarPreviewTests(unittest.TestCase):
    def test_meeting_update_converts_embedded_outlook_zone_and_unfolds_values(self):
        invite = source([
            "METHOD:REQUEST", "BEGIN:VTIMEZONE", "TZID:Custom Pacific",
            "BEGIN:STANDARD", "DTSTART:19700101T020000", "TZOFFSETFROM:-0800", "TZOFFSETTO:-0800",
            "END:STANDARD", "END:VTIMEZONE", "BEGIN:VEVENT", "UID:one", "SEQUENCE:3",
            "SUMMARY:Design review\\, con", " tinuation", "LOCATION:Microsoft Teams Meeting",
            "DTSTART;TZID=Custom Pacific:20261216T133500", "DURATION:PT55M",
            'ORGANIZER;CN="Rivera, Jules":mailto:jules@example.invalid',
            "ATTENDEE;CN=Alex:mailto:alex@example.invalid", "END:VEVENT",
        ])
        self.addCleanup(time.tzset)
        with patch.dict(os.environ, TZ="Australia/Brisbane"):
            time.tzset()
            event, = preview([invite, invite])["events"]
        self.assertEqual(event["kind"], "Meeting update")
        self.assertEqual(event["when"], "Thu, 17 Dec 2026 · 7:35 AM – 8:30 AM AEST")
        self.assertEqual(event["title"], "Design review, continuation")
        self.assertEqual(event["location"], "Microsoft Teams Meeting")
        self.assertEqual(event["organizer"]["name"], "Rivera, Jules")
        self.assertEqual(event["guests"], [{"name": "Alex", "address": "alex@example.invalid"}])

    def test_cancellation_all_day_end_and_multiple_occurrences(self):
        invite = source(["METHOD:CANCEL", "BEGIN:VEVENT", "UID:series", "SUMMARY:Review",
                         "DTSTART;VALUE=DATE:20261216", "DTEND;VALUE=DATE:20261218",
                         "RECURRENCE-ID;VALUE=DATE:20261216", "END:VEVENT",
                         "BEGIN:VEVENT", "UID:series", "SUMMARY:Review",
                         "RECURRENCE-ID;VALUE=DATE:20261223", "END:VEVENT"])
        result = preview([{"data": encoded(b"wrong format"), "content_type": "text/calendar"}, invite])
        self.assertTrue(result["unreadable"])
        first, second = result["events"]
        self.assertEqual(first["kind"], "Meeting cancelled")
        self.assertEqual(first["when"], "Wed, 16 Dec 2026 – Thu, 17 Dec 2026 · All day")
        self.assertTrue(first["occurrence"])
        self.assertEqual(second["when"], "")

    def test_unnamed_alternative_and_named_binary_parts_retain_downloadable_bytes(self):
        data = b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n"
        for header in ("text/calendar; method=REQUEST", 'application/octet-stream; name="Invite.ICS"'):
            part = email.message_from_bytes(
                ("Content-Type: " + header + "\r\nContent-Transfer-Encoding: base64\r\n\r\n").encode()
                + base64.b64encode(data), policy=email.policy.default)
            body = payload(part, "1")["body"]
            self.assertEqual(decoded(body["data"]), data)
            self.assertIsNone(body["attachmentId"])
