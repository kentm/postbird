"""Read meeting information from iCalendar MIME parts for the Postbird reader."""

import base64
from datetime import date, datetime, timedelta, timezone
from email.message import Message
import json
import sys
from urllib.parse import unquote

import gi

gi.require_version("ICalGLib", "4.0")
from gi.repository import GLib, ICalGLib as ICal


def property_text(component, kind):
    prop = component.get_first_property(kind)
    return (prop.get_value_as_string() or "") if prop else ""


def participant(prop):
    name = prop.get_first_parameter(ICal.ParameterKind.CN_PARAMETER)
    address = prop.get_value_as_string() or ""
    if address.lower().startswith("mailto:"):
        address = unquote(address[7:])
    return {"name": (name.get_cn() if name else "") or "", "address": address}


def local_time(value, calendar, prop):
    if not value or value.is_null_time() or not value.is_valid_time():
        return None, ""
    day = date(value.get_year(), value.get_month(), value.get_day())
    if value.is_date():
        return day, ""
    tzparam = prop.get_first_parameter(ICal.ParameterKind.TZID_PARAMETER) if prop else None
    tzid = tzparam.get_tzid() if tzparam else ""
    zone = value.get_timezone()
    if tzid:
        zone = calendar.get_timezone(tzid) or zone or ICal.Timezone.get_builtin_timezone(tzid)
    if zone or value.is_utc():
        stamp = value.as_timet_with_zone(zone or ICal.Timezone.get_utc_timezone())
        local = datetime.fromtimestamp(stamp, timezone.utc).astimezone()
        return local, local.tzname() or ""
    # Floating values stay at their stated wall time. Preserve an unrecognized
    # zone name as well, so it cannot be mistaken for local time.
    wall = datetime(day.year, day.month, day.day, value.get_hour(), value.get_minute(), value.get_second())
    return wall, tzid


def meeting_time(event, calendar):
    kinds = ICal.PropertyKind
    start_prop = event.get_first_property(kinds.DTSTART_PROPERTY)
    start, zone = local_time(event.get_dtstart(), calendar, start_prop)
    if start is None:
        return ""
    end_prop = event.get_first_property(kinds.DTEND_PROPERTY)
    end, end_zone = local_time(event.get_dtend(), calendar, end_prop or start_prop)
    day_format = "%a, %-d %b %Y"
    if not isinstance(start, datetime):
        last = end - timedelta(days=1) if type(end) is date and end > start else start
        dates = start.strftime(day_format)
        if last > start:
            dates += " – " + last.strftime(day_format)
        return dates + " · All day"
    first = start.strftime(day_format + " · %-I:%M %p")
    if not isinstance(end, datetime) or end == start:
        return (first + " " + zone).rstrip()
    if zone != end_zone:
        first += " " + zone
    last = end.strftime("%-I:%M %p" if start.date() == end.date() else day_format + " · %-I:%M %p")
    return (first + " – " + last + " " + end_zone).rstrip()


def read_events(source):
    data = base64.urlsafe_b64decode(source["data"] + "===")
    content_type = Message()
    content_type["Content-Type"] = source["content_type"]
    try:
        text = data.decode("utf-8-sig")
    except UnicodeDecodeError:
        text = data.decode(content_type.get_content_charset() or "utf-8", errors="replace")
    calendar = ICal.Component.new_from_string(text)
    if not calendar or calendar.isa() != ICal.ComponentKind.VCALENDAR_COMPONENT:
        return
    kinds = ICal.PropertyKind
    method = (property_text(calendar, kinds.METHOD_PROPERTY) or content_type.get_param("method") or "").upper()
    event = calendar.get_first_component(ICal.ComponentKind.VEVENT_COMPONENT)
    while event:
        sequence = event.get_sequence()
        status = property_text(event, kinds.STATUS_PROPERTY).upper()
        if method == "CANCEL" or status == "CANCELLED":
            kind = "Meeting cancelled"
        elif method == "REQUEST":
            kind = "Meeting update" if sequence > 0 else "Meeting invitation"
        else:
            kind = {"REPLY": "Attendance reply", "COUNTER": "Proposed meeting change"}.get(method, "Calendar event")
        organizer = event.get_first_property(kinds.ORGANIZER_PROPERTY)
        guests = []
        guest = event.get_first_property(kinds.ATTENDEE_PROPERTY)
        while guest:
            guests.append(participant(guest))
            guest = event.get_next_property(kinds.ATTENDEE_PROPERTY)
        recurrence_id = property_text(event, kinds.RECURRENCEID_PROPERTY)
        details = {
            "kind": kind, "title": event.get_summary() or "", "when": meeting_time(event, calendar),
            "location": event.get_location() or "", "organizer": participant(organizer) if organizer else None,
            "guests": guests, "description": event.get_description() or "",
            "recurrence": property_text(event, kinds.RRULE_PROPERTY), "occurrence": bool(recurrence_id),
        }
        uid = event.get_uid()
        key = (uid, recurrence_id, sequence, method, status) if uid else json.dumps(details, sort_keys=True)
        yield key, details
        event = calendar.get_next_component(ICal.ComponentKind.VEVENT_COMPONENT)


def preview(sources):
    events = {}
    unreadable = False
    for source in sources:
        try:
            found = False
            for key, details in read_events(source):
                found = True
                if key not in events:
                    events[key] = details
            unreadable |= not found
        except (ValueError, TypeError, LookupError, OverflowError, GLib.Error):
            unreadable = True
    return {"events": list(events.values()), "unreadable": unreadable}


if __name__ == "__main__":
    json.dump(preview(json.load(sys.stdin)), sys.stdout)
