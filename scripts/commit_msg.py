"""Validate the subject passed to Git's commit-msg hook."""
from pathlib import Path
import re
import sys

SUBJECT = re.compile(
    r"(?:feat|fix|perf|refactor|docs|test|build|ci|chore|style|revert)"
    r"(?:\([a-z0-9]+(?:-[a-z0-9]+)*\))?!?: \S(?:.*\S)?"
)
GENERATED = re.compile(r'(?:Merge .+|Revert ".+"|(?:fixup|squash|amend)! .+)')


def valid(subject: str) -> bool:
    return bool(GENERATED.fullmatch(subject) or
                (SUBJECT.fullmatch(subject) and not subject.endswith(".")))


if __name__ == "__main__":
    with Path(sys.argv[1]).open(encoding="utf-8") as message:
        subject = message.readline().rstrip("\r\n")
    if not valid(subject):
        sys.exit("Expected a Conventional Commit subject, e.g. "
                 "'fix(lanes): release expired helpers'. See AGENTS.md.")
