"""Generate sitemap files from the static Pages artifact."""
from pathlib import Path
from html.parser import HTMLParser
from urllib.parse import quote
import xml.etree.ElementTree as ET

BASE = "https://miskibin.github.io/synkopa/"
NS = "http://www.sitemaps.org/schemas/sitemap/0.9"

class Metadata(HTMLParser):
    def __init__(self):
        super().__init__()
        self.noindex = False
        self.canonical = None

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag == "meta" and (attrs.get("name") or "").lower() in {"robots", "googlebot"}:
            directives = (attrs.get("content") or "").lower().replace(",", " ").split()
            self.noindex |= "noindex" in directives or "none" in directives
        if tag == "link" and "canonical" in (attrs.get("rel") or "").lower().split():
            self.canonical = attrs.get("href")

def generate(root):
    urls = []
    docs = []
    for page in sorted(root.rglob("*.html")):
        relative = page.relative_to(root)
        if page.name in {"404.html", "500.html"} or any(p.startswith(".") for p in relative.parts):
            continue
        path = relative.as_posix()
        if page.name == "index.html":
            path = path[:-len("index.html")]
        url = BASE + quote(path, safe="/")
        meta = Metadata()
        meta.feed(page.read_text(encoding="utf-8"))
        if meta.noindex or (meta.canonical and meta.canonical != url):
            continue
        urls.append(url)
        if relative.parts[0] == "docs":
            docs.append(url)

    for target, entries in [(root / "sitemap.xml", urls), (root / "docs/sitemap.xml", docs)]:
        if not entries:
            raise ValueError(f"No indexable pages for {target}")
        ET.register_namespace("", NS)
        tree = ET.Element(f"{{{NS}}}urlset")
        for url in sorted(set(entries)):
            ET.SubElement(ET.SubElement(tree, f"{{{NS}}}url"), f"{{{NS}}}loc").text = url
        ET.indent(tree, space="  ")
        ET.ElementTree(tree).write(target, encoding="utf-8", xml_declaration=True)
        assert len(ET.parse(target).getroot()) == len(set(entries))
        print(f"{target}: {len(set(entries))} URLs")

if __name__ == "__main__":
    import sys
    generate(Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parents[1] / "site")
