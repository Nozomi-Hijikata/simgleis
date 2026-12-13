import unittest

from scripts.commit_msg import valid


class CommitSubject(unittest.TestCase):
    def test_accepted(self):
        for line in (
            "fix: stop the helper", "perf(sim-io): reuse captures",
            "feat(cli)!: rename a flag", "feat!: change the default",
            "Merge branch 'main'", 'Revert "fix: stop the helper"',
            "fixup! feat: add a lane", "squash! old title", "amend! old title",
        ):
            with self.subTest(line=line):
                self.assertTrue(valid(line))

    def test_rejected(self):
        for line in (
            "", "update stuff", "FIX: uppercase", "feat(): empty scope",
            "fix(Lanes): invalid scope", "docs:no space", "foo: unknown",
            "fix:  extra space", "feat: ", "docs: trailing period.",
        ):
            with self.subTest(line=line):
                self.assertFalse(valid(line))
