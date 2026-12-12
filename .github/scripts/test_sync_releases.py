import subprocess
import unittest
from unittest.mock import patch

from sync_releases import github_items, sync_releases


class ReleaseSyncTests(unittest.TestCase):
    def setUp(self):
        self.sha = "a" * 40
        self.rows = {"0.1.0": {"cksum": "checksum", "yanked": False}}
        self.index = self.enterContext(patch("sync_releases.published_versions", return_value=self.rows))
        self.commit = self.enterContext(patch("sync_releases.published_commit", return_value=self.sha))
        self.github = {"tags": [], "releases": []}
        self.enterContext(patch("sync_releases.github_items", side_effect=self.github.__getitem__))
        self.shell = self.enterContext(patch("sync_releases.subprocess"))
        self.shell.check_output.return_value = self.sha + "\n"
        self.sleep = self.enterContext(patch("sync_releases.time.sleep"))

    def test_new_release_uses_published_commit_and_crate_link_after_index_catches_up(self):
        self.index.side_effect = [{}, self.rows]
        sync_releases("example", "0.1.0", "0.1.0")
        self.sleep.assert_called_once()
        self.commit.assert_called_once_with("example", "0.1.0", "checksum")
        self.shell.run.assert_called_once()
        command = self.shell.run.call_args.args[0]
        self.assertEqual(command[:6], ["gh", "release", "create", "v0.1.0", "--target", self.sha])
        self.assertIn("--generate-notes", command)
        self.assertIn("https://crates.io/crates/example/0.1.0", command[command.index("--notes") + 1])

    def test_missing_version_and_wrong_publish_commit_block_release(self):
        with self.assertRaisesRegex(SystemExit, "not a published"):
            sync_releases("example", "0.1.0", "0.1.1")
        self.shell.check_output.return_value = "b" * 40
        with self.assertRaisesRegex(SystemExit, "different commit"):
            sync_releases("example", "0.1.0", "0.1.0")
        self.shell.run.assert_not_called()

    def test_backfill_uses_semver_order_and_leaves_older_releases_off_latest(self):
        self.rows.update({
            "0.1.10": {"cksum": "new", "yanked": False},
            "0.1.2": {"cksum": "older", "yanked": False},
            "0.1.11": {"cksum": "withdrawn", "yanked": True},
            "0.2.0-rc.1": {"cksum": "preview", "yanked": False},
            "1.0.0": {"cksum": "other", "yanked": False},
        })
        self.github["tags"] = [{"name": "v0.1.0", "commit": {"sha": self.sha}}]
        self.github["releases"] = [{"tag_name": "v0.1.0", "draft": False, "prerelease": False}]
        sync_releases("example", "0.1.0", "all")
        commands = [call.args[0] for call in self.shell.run.call_args_list if call.args[0][0] == "gh"]
        self.assertEqual([command[3] for command in commands], ["v0.1.2", "v0.1.10"])
        self.assertIn("--latest=false", commands[0])
        self.assertNotIn("--latest=false", commands[1])

    def test_matching_tag_without_a_release_can_be_completed_and_retried(self):
        self.github["tags"] = [{"name": "v0.1.0", "commit": {"sha": self.sha}}]
        sync_releases("example", "0.1.0", "0.1.0")
        self.github["releases"] = [{"tag_name": "v0.1.0", "draft": False, "prerelease": False}]
        sync_releases("example", "0.1.0", "0.1.0")
        self.shell.run.assert_called_once()

    def test_backfill_waits_for_the_manifest_and_preserves_a_higher_public_major(self):
        self.index.side_effect = [{}, self.rows]
        self.github["releases"] = [{"tag_name": "v1.0.0", "draft": False, "prerelease": False}]
        sync_releases("example", "0.1.0", "all")
        self.sleep.assert_called_once()
        self.assertIn("--latest=false", self.shell.run.call_args.args[0])

    def test_later_conflict_stops_the_backfill_before_any_tag_is_created(self):
        self.rows["0.2.0"] = {"cksum": "newer", "yanked": False}
        self.github["tags"] = [{"name": "v0.2.0", "commit": {"sha": "b" * 40}}]
        with self.assertRaisesRegex(SystemExit, "Refusing to move"):
            sync_releases("example", "0.2.0", "all")
        self.assertFalse(any(call.args[0][0] == "gh" for call in self.shell.run.call_args_list))

    def test_draft_prerelease_or_release_missing_its_tag_requires_review(self):
        for draft, prerelease in [(True, False), (False, True), (False, False)]:
            with self.subTest(draft=draft, prerelease=prerelease):
                self.github["tags"] = (
                    [{"name": "v0.1.0", "commit": {"sha": self.sha}}] if draft or prerelease else []
                )
                self.github["releases"] = [
                    {"tag_name": "v0.1.0", "draft": draft, "prerelease": prerelease}
                ]
                with self.assertRaisesRegex(SystemExit, "Review"):
                    sync_releases("example", "0.1.0", "0.1.0")
        self.shell.run.assert_not_called()

    def test_backfill_requires_source_commit_on_main(self):
        self.shell.run.side_effect = subprocess.CalledProcessError(1, "git")
        with self.assertRaises(subprocess.CalledProcessError):
            sync_releases("example", "0.1.0", "all")
        self.shell.run.assert_called_once_with(
            ["git", "merge-base", "--is-ancestor", self.sha, "HEAD"], check=True
        )

    def test_github_reads_every_page(self):
        self.shell.check_output.return_value = b'[[{"name":"v0.2.0"}],[{"name":"v0.1.0"}]]'
        self.assertEqual([row["name"] for row in github_items("tags")], ["v0.2.0", "v0.1.0"])
