"""Regression tests for the GitHub Pages docs artifact and sitemaps."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
import xml.etree.ElementTree as ET

from generate_sitemaps import BASE, NS, generate, read_metadata


TRACKER = ("https://example.goatcounter.com/count", "https://gc.zgo.at/count.js")
TRACKER_TAG = f'<script data-goatcounter="{TRACKER[0]}" async src="{TRACKER[1]}"></script>'
VERIFICATION = "google0123456789abcdef.html"


def html(head=""):
    return f'<!doctype html>\n<html><head>\n{head}\n</head><body>Guide</body></html>\n'


class SiteArtifactTests(unittest.TestCase):
    def setUp(self):
        workdir = self.enterContext(TemporaryDirectory())
        self.root = Path(workdir)
        self.write("index.html", html(TRACKER_TAG))
        self.write("docs/index.html", html())
        self.write("docs/instruments.html", html())
        self.write(VERIFICATION, f"google-site-verification: {VERIFICATION}\n")

    def write(self, name, content):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")

    def read(self, name):
        return (self.root / name).read_text(encoding="utf-8")

    def urls(self, name):
        return {loc.text for loc in ET.parse(self.root / name).iter(f"{{{NS}}}loc")}

    def test_production_guide_has_matching_canonicals_and_one_tracker(self):
        homepage = self.read("index.html")
        for _ in range(2):  # Repreparing a deployed artifact must not double count.
            generate(self.root, prepare_docs=True)
            for name, canonical in [("index.html", "docs/"), ("instruments.html", "docs/instruments.html")]:
                content = self.read(f"docs/{name}")
                meta = read_metadata(content)
                self.assertEqual(meta.canonical, BASE + canonical)
                self.assertEqual(meta.goatcounter, [TRACKER])
                self.assertEqual(content.count('rel="canonical"'), 1)
            self.assertEqual(self.urls("docs/sitemap.xml"), {BASE + "docs/", BASE + "docs/instruments.html"})
            self.assertEqual(self.read("index.html"), homepage)

    def test_sitemap_only_leaves_preview_html_untouched(self):
        generate(self.root)
        self.assertEqual(self.read("docs/index.html"), html())
        self.assertEqual(self.read("docs/instruments.html"), html())

    def test_excludes_verification_and_non_indexable_guides(self):
        noindex = html('<meta name="robots" content="noindex">')
        alternate = html(f'<link rel="canonical" href="{BASE}docs/">')
        self.write("docs/hidden.html", noindex)
        self.write("docs/alternate.html", alternate)
        generate(self.root, prepare_docs=True)
        self.assertEqual(self.urls("sitemap.xml"), {BASE, BASE + "docs/", BASE + "docs/instruments.html"})
        self.assertEqual(self.urls("docs/sitemap.xml"), {BASE + "docs/", BASE + "docs/instruments.html"})
        self.assertEqual(self.read(VERIFICATION), f"google-site-verification: {VERIFICATION}\n")
        self.assertEqual(self.read("docs/hidden.html"), noindex)
        self.assertEqual(self.read("docs/alternate.html"), alternate)

    def test_rejects_mismatched_or_duplicate_trackers(self):
        for tags in [TRACKER_TAG.replace("example.goatcounter", "other.goatcounter"), TRACKER_TAG * 2]:
            with self.subTest(tags=tags):
                self.write("docs/index.html", html(tags))
                with self.assertRaisesRegex(ValueError, "exactly one matching GoatCounter tracker"):
                    generate(self.root, prepare_docs=True)

    def test_requires_existing_homepage_tracker_in_production(self):
        self.write("index.html", html())
        with self.assertRaisesRegex(ValueError, "one GoatCounter tracker"):
            generate(self.root, prepare_docs=True)


if __name__ == "__main__":
    unittest.main()
