#!/usr/bin/env python3
"""What the skill's uv projects and dependabot.yml must agree on:
`python3 -I test_venvs.py`, with no venv."""

import re
import tomllib
import unittest
from pathlib import Path

SKILL = Path(__file__).resolve().parents[1]
DEPENDABOT = SKILL.parents[2] / ".github/dependabot.yml"
UNIT_DAYS = {"day": 1, "week": 7}


class Cooldown(unittest.TestCase):
    def test_a_project_resolves_to_no_release_younger_than_dependabot_names(self):
        # a release Dependabot names and uv can't see yet fails its update
        entry = DEPENDABOT.read_text().split("package-ecosystem: uv\n")[1].split("- package-ecosystem:")[0]
        cooldown = int(re.search(r"^ +default-days: (\d+)$", entry, re.M)[1])
        projects = sorted(SKILL.glob("venvs/*/pyproject.toml"))
        self.assertTrue(projects)
        for project in projects:
            with self.subTest(project.parent.name):
                count, unit = tomllib.loads(project.read_text())["tool"]["uv"]["exclude-newer"].split()
                self.assertEqual(int(count) * UNIT_DAYS[unit.removesuffix("s")], cooldown)


if __name__ == "__main__":
    unittest.main()
