"""Turns "Report as AI" issues into entries of the community blocklist.

Runs in GitHub Actions (.github/workflows/ai-reports.yml), Python standard library only.

Rules (fair to real artists, hard to abuse):
- An issue labelled `ai-report` names one Spotify artist ID and gives evidence.
- Everyone who reports the same artist counts once: the issue author, a 👍 on the
  issue, or another issue for the same artist.
- 3 or more different people + a public https evidence link -> added as a
  [[suspect]] (hidden only in strict mode). The issue gets a comment.
- The repository owner adds the label `confirmed` -> added as an [[artist]]
  (hidden whenever "Hide AI songs" is on) and the issue is closed.
- The label `rejected` (owner) stops an artist from ever being added this way.
Kickgate downloads the list from GitHub when it starts, so additions reach every
user without a new release.
"""

import json
import os
import re
import sys
import urllib.request

LIST = "blocklist/ai-artists.toml"
NEEDED = 3
ID_RE = re.compile(r"\b([0-9A-Za-z]{22})\b")
LINK_RE = re.compile(r"https://[^\s)\]>\"']+")


def api(path, method="GET", body=None):
    req = urllib.request.Request(
        "https://api.github.com/repos/" + os.environ["GITHUB_REPOSITORY"] + path,
        method=method,
        data=json.dumps(body).encode() if body is not None else None,
        headers={
            "Authorization": "Bearer " + os.environ["GITHUB_TOKEN"],
            "Accept": "application/vnd.github+json",
            "User-Agent": "kickgate-ai-reports",
        },
    )
    with urllib.request.urlopen(req) as r:
        text = r.read().decode()
        return json.loads(text) if text else None


def pages(path):
    out, page = [], 1
    while True:
        sep = "&" if "?" in path else "?"
        got = api(f"{path}{sep}per_page=100&page={page}")
        out.extend(got)
        if len(got) < 100:
            return out
        page += 1


def section(body, title):
    """The text under '### <title>' in an issue made from the template."""
    m = re.search(r"###\s*" + re.escape(title) + r"\s*\n(.*?)(?=\n###|\Z)", body or "", re.S | re.I)
    if not m:
        return ""
    text = m.group(1).strip()
    return "" if text == "_No response_" else text


def parse(issue):
    body = issue.get("body") or ""
    ids = ID_RE.findall(section(body, "Spotify artist ID"))
    if not ids:
        return None
    links = LINK_RE.findall(section(body, "Evidence"))
    name = section(body, "Artist name") or issue["title"].split(":", 1)[-1].strip()
    return {"id": ids[0], "name": name.splitlines()[0][:80], "evidence": links[0] if links else ""}


def known_ids(text):
    return set(re.findall(r'^id\s*=\s*"([0-9A-Za-z]{22})"', text, re.M))


def toml_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def entry(kind, a, note):
    return f"\n[[{kind}]]\nid = {toml_str(a['id'])}\nname = {toml_str(a['name'])}\nevidence = {toml_str(a['evidence'])}\nnote = {toml_str(note)}\n"


def decide(reports, owner, listed):
    """reports: [{issue, id, name, evidence, reporters:set, labels:set}] ->
    (suspects, confirmed) lists of (artist dict, [issue numbers])."""
    by_id = {}
    for r in reports:
        by_id.setdefault(r["id"], []).append(r)
    suspects, confirmed = [], []
    for aid, rs in by_id.items():
        if aid in listed:
            continue
        labels = set().union(*(r["labels"] for r in rs))
        if "rejected" in labels:
            continue
        evidence = next((r["evidence"] for r in rs if r["evidence"]), "")
        if not evidence:
            continue
        a = {"id": aid, "name": rs[0]["name"], "evidence": evidence}
        nums = [r["issue"] for r in rs]
        if "confirmed" in labels:
            confirmed.append((a, nums))
        elif len(set().union(*(r["reporters"] for r in rs))) >= NEEDED:
            suspects.append((a, nums))
    return suspects, confirmed


def main():
    owner = os.environ["GITHUB_REPOSITORY"].split("/")[0].lower()
    issues = [i for i in pages("/issues?state=open&labels=ai-report") if "pull_request" not in i]
    reports = []
    for i in issues:
        a = parse(i)
        if not a:
            continue
        reporters = {i["user"]["login"].lower()}
        if i.get("reactions", {}).get("+1", 0):
            for r in pages(f"/issues/{i['number']}/reactions?content=%2B1"):
                reporters.add(r["user"]["login"].lower())
        # only the owner's labels count (anyone can't label, but be explicit)
        labels = {l["name"] for l in i.get("labels", [])}
        reports.append({"issue": i["number"], "reporters": reporters, "labels": labels, **a})

    text = open(LIST, encoding="utf-8").read()
    suspects, confirmed = decide(reports, owner, known_ids(text))
    if not suspects and not confirmed:
        print("nothing to add")
        return
    for a, nums in confirmed:
        text += entry("artist", a, f"Confirmed by the maintainer from community reports (#{', #'.join(map(str, nums))})")
    for a, nums in suspects:
        text += entry("suspect", a, f"Reported as AI by several Kickgate users (#{', #'.join(map(str, nums))})")
    open(LIST, "w", encoding="utf-8").write(text)
    # tell the workflow what to say in the commit and on the issues
    out = {"confirmed": [[a["name"], n] for a, n in confirmed], "suspects": [[a["name"], n] for a, n in suspects]}
    with open(os.environ.get("REPORT_OUT", "ai-reports.json"), "w") as f:
        json.dump(out, f)
    print(json.dumps(out))


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "test":
        r = lambda n, who, labels=(), ev="https://x.example/a": {"issue": n, "id": "A" * 22, "name": "Fake", "evidence": ev, "reporters": set(who), "labels": set(labels)}
        assert decide([r(1, ["a"]), r(2, ["b"])], "o", set()) == ([], [])
        s, c = decide([r(1, ["a", "b"]), r(2, ["c"])], "o", set())
        assert len(s) == 1 and s[0][1] == [1, 2] and not c
        assert decide([r(1, ["a", "b", "c"], ev="")], "o", set()) == ([], [])
        assert decide([r(1, ["a", "b", "c"])], "o", {"A" * 22}) == ([], [])
        assert decide([r(1, ["a", "b", "c"], ["rejected"])], "o", set()) == ([], [])
        s, c = decide([r(1, ["a"], ["confirmed"])], "o", set())
        assert c and not s
        body = "### Artist name\n\nFake Band\n\n### Spotify artist ID\n\n2GRtyAXWUiisGYub5SGMrb\n\n### Evidence\n\nSee https://example.com/x for it"
        assert parse({"body": body, "title": "AI artist: Fake"}) == {"id": "2GRtyAXWUiisGYub5SGMrb", "name": "Fake Band", "evidence": "https://example.com/x"}
        print("ok")
    else:
        main()
