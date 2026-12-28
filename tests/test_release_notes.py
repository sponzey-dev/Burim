import unittest

from scripts.release_notes import release_notes


def readme(tag, description):
    return f"""## History

### [{tag}](https://github.com/sponzey-dev/Burim/releases/tag/{tag})

- {description}

### [v0.0.4](https://github.com/sponzey-dev/Burim/releases/tag/v0.0.4)

- Previous changes.
"""


class ReleaseNotesTest(unittest.TestCase):
    def test_notes_follow_the_tag_and_both_languages(self):
        for version, summary in (("0.0.5", "Update checks"), ("0.0.6", "Faster startup")):
            tag = f"v{version}"
            body = release_notes(
                tag, "sponzey-dev/Burim", readme(tag, summary), readme(tag, "새 기능")
            )
            self.assertIn(f"- {summary}", body)
            self.assertIn("- 새 기능", body)
            self.assertIn(f"Burim_{version}_macos_arm64.dmg", body)
            for section in ("english", "한국어"):
                self.assertIn(f"https://github.com/sponzey-dev/Burim/blob/{tag}/HISTORY.md#{section}", body)
            self.assertNotIn("Previous changes", body)

    def test_each_language_requires_nonempty_notes_for_the_exact_tag(self):
        for korean in (readme("v0.0.6", "다른 버전"), readme("v0.0.5", "  ").replace("-   ", "")):
            with self.assertRaisesRegex(ValueError, "README.ko.md"):
                release_notes(
                    "v0.0.5", "sponzey-dev/Burim", readme("v0.0.5", "Changes"), korean
                )
