# Travel pack

Search flights and hotels with typed request runes and checked result runes.
All bundled offers, carriers, hotels and travellers are synthetic.

## Runes

- `FLIGHTS` (read): find fares by airports, date, adults, cabin, stops and price.
  Without `depart`, offline search compares all sample dates. Defaults are one
  adult, economy and price sort; other sorts are duration and departure.
- `FARE` (message): one flight offer. Its price is the total for the requested
  adults, and its required source is `sample` or the live site's domain.
- `HOTELS` (read): find available stays by city, dates and guests, optionally
  limiting nightly price or sorting by price, rating or distance from `near`.
- `STAY` (message): one hotel offer, with nightly price, stars, area and source.
- `BOOK` (write): name an offer and travellers for human confirmation. The tool
  always reports `not run: BOOK` on stderr and never makes a booking.

## Access and operation

Offline mode reads only `data/sample.json`; it needs no database, shell or web.
Live mode uses Python `urllib` for read-only HTTPS requests to Ryanair's public
flight availability endpoint. It does not use credentials or carry out bookings.

From the repository root:

    PYTHONPATH=packs python3 packs/travel/tool.py < packs/travel/requests.runes
    printf '%s\n' '[FLIGHTS:from=SAN:to=JFK:depart=2027-01-15]' | PYTHONPATH=packs python3 packs/travel/tool.py --live
    CODE_RUNES=code-runes sh packs/check-tool.sh travel
    cd packs/travel && python3 -m unittest -v test_tool.py

Stdout contains result runes only. No matches, unsupported requests and network
errors are explained on stderr; live mode never substitutes sample prices.

## Limitations

Round trips (`back`), live hotel search and live non-economy cabins are not yet
supported. Live flights require an exact departure date and come from one source,
so routes it does not serve return no results. Sample availability is static;
this is not a reservation system and prices are not a guarantee of availability.
