import unittest

from next_version import latest_version, next_version


class ReleaseVersionTests(unittest.TestCase):
    def test_breaking_release_uses_the_latest_zero_x_crate(self):
        versions = ["0.1.0", "1.0.0", "0.2.0-rc.1"]
        base = latest_version(versions, manifest_major=0)
        self.assertEqual(base, (0, 1, 0))
        self.assertEqual(next_version(base, ["feat!: add model tables"]), (0, 2, 0))

    def test_breaking_footer_on_zero_x_takes_precedence_over_fixes(self):
        messages = ["fix: handle missing rows", "refactor: rename API\n\nBREAKING CHANGE: rename"]
        self.assertEqual(next_version((0, 2, 4), messages), (0, 3, 0))

    def test_followup_fix_stays_on_the_corrected_release_line(self):
        base = latest_version(["0.1.0", "0.2.0", "1.0.0"], manifest_major=0)
        self.assertEqual(next_version(base, ["fix: handle empty rows"]), (0, 2, 1))

    def test_stable_major_bumps_after_an_explicit_transition(self):
        self.assertEqual(next_version((1, 2, 3), ["refactor!: change API"]), (2, 0, 0))
