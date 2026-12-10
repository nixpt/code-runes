"""Standard-library regression tests for the travel tool."""

import os
from pathlib import Path
import subprocess
import sys
import unittest


HERE = Path(__file__).resolve().parent
PACKS = HERE.parent


class TravelToolTests(unittest.TestCase):
    def run_tool(self, request, *args):
        env = os.environ.copy()
        env["PYTHONPATH"] = str(PACKS)
        return subprocess.run(
            [sys.executable, "tool.py", *args],
            cwd=HERE,
            env=env,
            input=request + "\n",
            text=True,
            capture_output=True,
            check=False,
        )

    def fields(self, output):
        result = []
        for line in output.splitlines():
            fields = {}
            for part in line[1:-1].split(":")[1:]:
                key, value = part.split("=", 1)
                fields[key] = value
            result.append((line[1:].split(":", 1)[0], fields))
        return result

    def assert_success(self, completed):
        self.assertEqual(completed.returncode, 0, completed.stderr)

    def test_fare_filters_sorts_and_totals_for_two_adults(self):
        completed = self.run_tool(
            "[FLIGHTS:from=SAN:to=JFK:depart=2027-01-15:adults=2:"
            "cabin=economy:sort=duration:max_stops=0:max_price=USD500]"
        )
        self.assert_success(completed)
        rows = self.fields(completed.stdout)
        self.assertEqual([row["flight"] for _, row in rows], ["XTR305", "XTR101"])
        self.assertEqual([row["price"] for _, row in rows], ["USD438", "USD379"])
        self.assertTrue(all(row["source"] == "sample" for _, row in rows))

    def test_hotels_apply_price_place_and_capacity_filters(self):
        completed = self.run_tool(
            "[HOTELS:city=New York:checkin=2027-01-15:checkout=2027-01-18:"
            "guests=2:max_price=USD250:sort=price:near=Times Square]"
        )
        self.assert_success(completed)
        rows = self.fields(completed.stdout)
        self.assertEqual(
            [row["name"] for _, row in rows],
            ["Harbor Sample Hotel", "Midtown Sample Inn", "Garden Sample House"],
        )
        self.assertEqual([row["price"] for _, row in rows], ["USD140", "USD175", "USD220"])
        self.assertTrue(all(row["source"] == "sample" for _, row in rows))

    def test_flight_without_date_finds_cheapest_sample_day(self):
        completed = self.run_tool("[FLIGHTS:from=SAN:to=JFK:sort=price]")
        self.assert_success(completed)
        rows = self.fields(completed.stdout)
        self.assertEqual(rows[0][1]["flight"], "XTR204")
        self.assertEqual(rows[0][1]["depart"], "2027-01-16")
        self.assertEqual(rows[0][1]["price"], "USD109")

    def test_hotel_distance_sort_uses_requested_place(self):
        completed = self.run_tool(
            "[HOTELS:city=New York:checkin=2027-01-15:checkout=2027-01-18:"
            "guests=2:sort=distance:near=Central Park]"
        )
        self.assert_success(completed)
        rows = self.fields(completed.stdout)
        self.assertEqual(
            [row["name"] for _, row in rows],
            ["Garden Sample House", "Times Sample Lodge", "Midtown Sample Inn", "Harbor Sample Hotel"],
        )

    def test_no_match_has_empty_stdout_and_an_explanation(self):
        completed = self.run_tool("[FLIGHTS:from=SAN:to=LGA:depart=2027-01-15]")
        self.assert_success(completed)
        self.assertEqual(completed.stdout, "")
        self.assertIn("no fares", completed.stderr.lower())

    def test_book_is_named_but_never_run(self):
        completed = self.run_tool("[BOOK:offer=XTR101:traveller0=Sample Traveller]")
        self.assert_success(completed)
        self.assertEqual(completed.stdout, "")
        self.assertIn("not run: BOOK", completed.stderr)


if __name__ == "__main__":
    unittest.main()
