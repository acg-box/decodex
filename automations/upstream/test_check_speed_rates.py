"""Offline checks for the daily comparison. Examples are synthetic."""

import unittest

from automations.upstream.check_speed_rates import check


DATA = {
    "business_fast_until": "2027-01-01T00:00:00-08:00",
    "eligible_credits_until": "2027-03-01T00:00:00-08:00",
    "priority": [{"models": ["gpt-7-a", "gpt-7-b"], "included": 2.5, "credits": 2}],
    "ultrafast": [{"models": ["gpt-7-a"], "included": 6, "credits": 6,
                   "eligible_credits": 3, "max_speed": 4}],
}
PRICING = r"""
Fast
Fast uses the Standard rate through December 31, 2026.
| Model | Included usage | Credits / PAYG |
| --- | --- | --- |
| GPT-7 A<br />GPT-7 B | 2.5x | 2x |
Ultrafast
| Model | Included usage | Credits / PAYG |
| --- | --- | --- |
| GPT-7 A | 6x | 3x\* / 6x |
Credits cost 3x the Standard rate through February 28, 2027.
"""
SPEED = "GPT-7 A generates tokens at up to 4 times its Standard speed."


class CheckRates(unittest.TestCase):
    def test_review_changes_even_without_a_new_binary(self):
        self.assertEqual(check(DATA, PRICING, SPEED), [])
        for old, new in (("2.5x", "3x"), ("2x", "4x"), ("3x", "5x"),
                         ("GPT-7 B", "GPT-7 C"), ("December 31", "December 30"),
                         ("February 28", "February 27")):
            with self.subTest(change=old):
                self.assertTrue(check(DATA, PRICING.replace(old, new), SPEED))
        for old, new in (("4 times", "5 times"), ("GPT-7 A", "GPT-7 B")):
            with self.subTest(change=old):
                self.assertTrue(check(DATA, PRICING, SPEED.replace(old, new)))

    def test_unknown_columns_or_missing_table_is_not_a_match(self):
        for text in ("", PRICING.replace("Included usage", "Price"), PRICING.split("Ultrafast")[0]):
            with self.assertRaises(ValueError):
                check(DATA, text, SPEED)
