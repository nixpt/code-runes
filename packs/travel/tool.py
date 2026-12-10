#!/usr/bin/env python3
"""Answer FLIGHTS and HOTELS runes from synthetic data or a public fare API."""

import argparse
from datetime import date, datetime
from decimal import Decimal, InvalidOperation
import json
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request

from runes import Pack, money, note


HERE = os.path.dirname(os.path.abspath(__file__))
SAMPLE_DATA = os.path.join(HERE, "data", "sample.json")
LIVE_URL = "https://www.ryanair.com/api/booking/v4/en-ie/availability"
LIVE_SOURCE = urllib.parse.urlparse(LIVE_URL).netloc
MONEY = re.compile(r"^([A-Z]{3})([0-9]+(?:\.[0-9]{1,2})?)$")


def price_limit(value):
    """Return (currency, amount), or None when there is no price cap."""
    if not value:
        return None
    match = MONEY.fullmatch(value)
    if not match:
        raise ValueError("max_price must be a valid money value")
    return match.group(1), Decimal(match.group(2))


def load_sample():
    with open(SAMPLE_DATA, encoding="utf-8") as stream:
        return json.load(stream, parse_float=Decimal)


def sample_fares(data, request):
    if request.get("back"):
        note("FLIGHTS: round trips (back) are not supported; no fares")
        return []
    adults = int(request.get("adults", "1"))
    cabin = request.get("cabin", "economy")
    cap = price_limit(request.get("max_price"))
    rows = []
    for offer in data["flights"]:
        if offer["from"] != request["from"] or offer["to"] != request["to"]:
            continue
        if request.get("depart") and offer["depart"] != request["depart"]:
            continue
        if offer["cabin"] != cabin or offer["seats"] < adults:
            continue
        if "max_stops" in request and offer["stops"] > int(request["max_stops"]):
            continue
        total = Decimal(offer["price"]) * adults
        if cap and (offer["currency"] != cap[0] or total > cap[1]):
            continue
        row = dict(offer)
        row.update(total=total, source="sample")
        rows.append(row)

    sort = request.get("sort", "price")
    if sort == "duration":
        rows.sort(key=lambda row: (row["minutes"], row["total"], row["depart"], row["flight"]))
    elif sort == "departure":
        rows.sort(key=lambda row: (row["depart"], row["leaves"], row["total"], row["flight"]))
    else:
        rows.sort(key=lambda row: (row["total"], row["depart"], row["leaves"], row["flight"]))
    return rows


def sample_stays(data, request):
    checkin = date.fromisoformat(request["checkin"])
    checkout = date.fromisoformat(request["checkout"])
    if checkout <= checkin:
        note("HOTELS: checkout must be after checkin; no stays")
        return []
    guests = int(request.get("guests", "1"))
    cap = price_limit(request.get("max_price"))
    near = request.get("near", "").casefold()
    rows = []
    for hotel in data["hotels"]:
        if hotel["city"].casefold() != request["city"].casefold():
            continue
        if hotel["max_guests"] < guests:
            continue
        if not (date.fromisoformat(hotel["available_from"]) <= checkin
                and checkout <= date.fromisoformat(hotel["available_to"])):
            continue
        if cap and (hotel["currency"] != cap[0] or Decimal(hotel["price"]) > cap[1]):
            continue
        places = {name.casefold(): metres for name, metres in hotel["places"].items()}
        if near and near not in places:
            continue
        row = dict(hotel)
        row["distance"] = places[near] if near else hotel["center_distance"]
        rows.append(row)

    sort = request.get("sort", "price")
    if sort == "rating":
        rows.sort(key=lambda row: (-row["rating"], row["price"], row["name"]))
    elif sort == "distance":
        rows.sort(key=lambda row: (row["distance"], row["price"], row["name"]))
    else:
        rows.sort(key=lambda row: (row["price"], row["name"]))
    return rows


def parse_iso(value):
    return datetime.fromisoformat(value.replace("Z", "+00:00"))


def live_fares(request):
    """Read published adult fares; never estimate or fill in a missing price."""
    if request.get("back"):
        note("live FLIGHTS: round trips (back) are not supported; no fares")
        return []
    if not request.get("depart"):
        note("live FLIGHTS: depart is required by the public source; no fares")
        return []
    if request.get("cabin", "economy") != "economy":
        note("live FLIGHTS: the public source only exposes economy fares; no fares")
        return []
    adults = int(request.get("adults", "1"))
    query = {
        "ADT": adults,
        "CHD": 0,
        "DateOut": request["depart"],
        "Destination": request["to"],
        "Disc": 0,
        "INF": 0,
        "Origin": request["from"],
        "TEEN": 0,
        "ToUs": "AGREED",
        "exists": "false",
        "promoCode": "",
        "IncludeConnectingFlights": "false",
        "FlexDaysBeforeOut": 0,
        "FlexDaysOut": 0,
        "FlexDaysBeforeIn": 0,
        "FlexDaysIn": 0,
        "RoundTrip": "false",
    }
    url = LIVE_URL + "?" + urllib.parse.urlencode(query)
    http_request = urllib.request.Request(
        url,
        headers={"Accept": "application/json", "User-Agent": "code-runes-travel/1.0"},
    )
    try:
        with urllib.request.urlopen(http_request, timeout=20) as response:
            payload = json.loads(response.read().decode("utf-8"), parse_float=Decimal)
    except (OSError, ValueError) as exc:
        note(f"live FLIGHTS: {LIVE_SOURCE} returned no usable data: {exc}")
        return []

    currency = payload.get("currency", "")
    if not re.fullmatch(r"[A-Z]{3}", currency):
        note(f"live FLIGHTS: {LIVE_SOURCE} did not provide a valid currency; no fares")
        return []
    cap = price_limit(request.get("max_price"))
    rows = []
    for trip in payload.get("trips", []):
        if trip.get("origin") != request["from"] or trip.get("destination") != request["to"]:
            continue
        for day in trip.get("dates", []):
            for flight in day.get("flights", []):
                number = re.sub(r"[^A-Z0-9]", "", flight.get("flightNumber", "").upper())
                times = flight.get("time") or []
                fares = (flight.get("regularFare") or {}).get("fares") or []
                adult_fare = next((fare for fare in fares if fare.get("type") == "ADT"), None)
                if not (3 <= len(number) <= 8) or len(times) != 2 or not adult_fare:
                    continue
                try:
                    amount = Decimal(str(adult_fare["amount"]))
                    leaves = parse_iso(times[0])
                    arrives = parse_iso(times[1])
                except (KeyError, TypeError, ValueError, InvalidOperation):
                    continue
                if amount < 0 or leaves.date().isoformat() != request["depart"]:
                    continue
                seats_left = flight.get("faresLeft", -1)
                if isinstance(seats_left, int) and 0 <= seats_left < adults:
                    continue
                segments = flight.get("segments") or []
                stops = max(0, len(segments) - 1)
                if stops > 3 or ("max_stops" in request and stops > int(request["max_stops"])):
                    continue
                total = amount * adults
                if cap and (currency != cap[0] or total > cap[1]):
                    continue
                duration = flight.get("duration", "")
                parts = duration.split(":")
                minutes = int(parts[0]) * 60 + int(parts[1]) if len(parts) == 3 else 10**9
                rows.append({
                    "flight": number,
                    "from": request["from"],
                    "to": request["to"],
                    "depart": leaves.date().isoformat(),
                    "leaves": leaves.strftime("%H%M"),
                    "arrives": arrives.strftime("%H%M"),
                    "stops": stops,
                    "minutes": minutes,
                    "total": total,
                    "currency": currency,
                    "source": LIVE_SOURCE,
                })

    sort = request.get("sort", "price")
    if sort == "duration":
        rows.sort(key=lambda row: (row["minutes"], row["total"], row["flight"]))
    elif sort == "departure":
        rows.sort(key=lambda row: (row["leaves"], row["total"], row["flight"]))
    else:
        rows.sort(key=lambda row: (row["total"], row["leaves"], row["flight"]))
    return rows


def fare_rune(pack, row):
    return pack.rune(
        "FARE",
        flight=row["flight"],
        from_=row["from"],
        to=row["to"],
        depart=row["depart"],
        leaves=row.get("leaves"),
        arrives=row.get("arrives"),
        stops=row["stops"],
        price=money(row["currency"], row["total"]),
        source=row["source"],
    )


def stay_rune(pack, row):
    return pack.rune(
        "STAY",
        name=row["name"],
        price=money(row["currency"], row["price"]),
        stars=row["stars"],
        area=row["area"],
        source="sample",
    )


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--live", action="store_true", help="query the public flight fare source")
    args = parser.parse_args(argv)
    pack = Pack.load("travel")
    data = None if args.live else load_sample()

    for intent, request in pack.requests(sys.stdin):
        try:
            if intent == "FLIGHTS":
                rows = live_fares(request) if args.live else sample_fares(data, request)
                if not rows:
                    note(f"no fares for {request['from']} to {request['to']}")
                for row in rows:
                    print(fare_rune(pack, row))
            elif intent == "HOTELS":
                if args.live:
                    note("live HOTELS: no supported public source; no stays")
                    continue
                rows = sample_stays(data, request)
                if not rows:
                    note(f"no stays for {request['city']}")
                for row in rows:
                    print(stay_rune(pack, row))
            elif intent == "BOOK":
                note(f"not run: BOOK offer={request.get('offer', '')}; a person must confirm it")
            else:
                note(f"not a request: {intent}; ignored")
        except (KeyError, TypeError, ValueError) as exc:
            note(f"{intent}: not answered: {exc}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
