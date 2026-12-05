"""Check the rendered manual and presenter for unlabeled disclosure triggers."""
from html.parser import HTMLParser
from pathlib import Path


class Check(HTMLParser):
    def __init__(self):
        super().__init__()
        self.trigger = None
        self.label = []

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        if tag != "summary" and "aria-expanded" not in attrs:
            return
        if attrs.get("data-slot") != "accordion-trigger":
            raise ValueError("Expandable controls must use the shared disclosure row")
        if tag != "summary" and (tag != "button" or attrs["aria-expanded"] not in ("true", "false")
                                 or not attrs.get("aria-controls")):
            raise ValueError("A disclosure button must identify its target and state")
        self.trigger = tag
        self.label = []

    def handle_data(self, data):
        if self.trigger:
            self.label.append(data)

    def handle_endtag(self, tag):
        if tag == self.trigger:
            if not any(part.strip() for part in self.label):
                raise ValueError("Disclosure triggers need visible label text")
            self.trigger = None


site = Path(__file__).resolve().parent
for page in [*site.joinpath("dist").rglob("*.html"), site.parent / "profiles/operator-demo/web/index.html"]:
    Check().feed(page.read_text(encoding="utf-8"))
