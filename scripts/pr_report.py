"""Write one advisory PR report from GitHub metadata and added lines only."""
import json
import os
import re
import subprocess
from collections import Counter
from pathlib import Path
from urllib.parse import urlencode

MARKER = "<!-- nus-pr-report:v1 -->"
BIDI = re.compile(r"[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]")
ENCODED = re.compile(r"[A-Za-z0-9+/]{256}")
HUNK = re.compile(r"^@@ -[0-9,]+ \+(\d+)")
FOCUS = {
    "CI and releases": r"^(\.github/workflows/|\.github/actions/|packaging/|scripts/pr_report\.py$|scripts/.*(release|sign-|installer))",
    "Dependencies and builds": r"(^|/)(Cargo\.(lock|toml)|build\.rs|package(-lock)?\.json|\.gitmodules)$|^vendor/",
    "Credentials and sync": r"^crates/(vault|sync)/|/src/(forge|passwords|autofill|sync\w*|notes_history)([./])",
    "Saved profiles": r"^crates/compat/|/src/(prefs|compatibility|notes_schema)\.",
    "Browser runtime": r"/src/(browser_runtime|webkit|remote|browser)\.|^scripts/fetch-cef",
}


def label(path):
    # Filenames are untrusted. Keep Markdown, mentions and control characters out.
    return chr(96) + re.sub(r"[^a-zA-Z0-9._/ -]", "?", path)[:160] + chr(96)


def signals(file):
    """Return at most one line reference per signal in each patch."""
    path = file["filename"]
    hits = {}
    if file["status"] == "removed":
        return hits
    if path.lower().endswith((".exe", ".dll", ".dylib", ".so", ".wasm", ".bin")):
        hits["Compiled file"] = None
    if BIDI.search(path):
        hits["Directional control in filename"] = None
    line = 0
    for row in (file.get("patch") or "").split("\n"):
        if match := HUNK.match(row):
            line = int(match[1])
        elif row.startswith("+"):
            if BIDI.search(row):
                hits.setdefault("Directional control", line)
            if len(row) > 2001:
                hits.setdefault("Long generated or minified line", line)
            if ENCODED.search(row[1:]):
                hits.setdefault("Long encoded-looking string", line)
            line += 1
        elif row.startswith(" "):
            line += 1
    return hits


def area(path):
    if path.startswith("crates/"):
        return path.split("/")[1]
    if path.startswith("spikes/composite/"):
        return "desktop"
    if path.startswith(".github/workflows/"):
        return "workflows"
    if path.endswith(".md"):
        return "docs"
    return path.split("/", 1)[0] if "/" in path else "root"


def render(pr, files, review):
    sha = pr["head"]["sha"]
    url = f"https://github.com/{os.environ['GITHUB_REPOSITORY']}/pull/{pr['number']}"
    counts = Counter()
    focus = {}
    flags = []
    unavailable = 0
    tests = 0
    for file in files:
        path = file["filename"]
        counts[area(path)] += 1
        tests += bool(re.search(r"(^|/)(tests/|test_|[^/]*\.shot$)", path))
        for name, pattern in FOCUS.items():
            if any(re.search(pattern, p) for p in (path, file.get("previous_filename", ""))):
                focus.setdefault(name, path)
        # GitHub can return zero changed lines for a binary addition or edit.
        if not file.get("patch") and (file.get("changes") or file["status"] in ("added", "modified")):
            unavailable += 1
        for reason, line in signals(file).items():
            location = f" L{line}" if line else ""
            flags.append(f"- {reason} in {label(path)}{location}")

    parts = [
        MARKER, f"### NUS review · {sha[:8]}", "",
        f"[{pr['changed_files']} {'file' if pr['changed_files'] == 1 else 'files'}]({url}/files) · +{pr['additions']} −{pr['deletions']} · "
        f"[CI and test results]({url}/checks)",
        " · ".join(f"{label(area)} ({n})" for area, n in counts.most_common(6)),
        "", f"**Dependency review** — {review}", "",
        "**Review notes · advisory**",
    ]
    for name, path in focus.items():
        parts.append(f"- {name} · {label(path)}")
    large = pr["changed_files"] > 30 or pr["additions"] + pr["deletions"] > 1000
    if large:
        parts.append("- Large change. Review handwritten code separately from generated files.")
    if focus and not tests:
        parts.append("- No standalone test files changed. Check existing coverage and the author's validation.")
    if tests:
        parts.append(f"- Test files changed · {tests}")
    if not (focus or flags or tests or large or unavailable) and len(files) == pr["changed_files"]:
        parts.append("- No additional review signals in the available diff.")
    parts.extend(flags[:8])
    if len(flags) > 8:
        parts.append(f"- {len(flags) - 8} additional file signals omitted.")
    if len(files) < pr["changed_files"] or unavailable:
        parts.append(f"- Partial diff. Received {len(files)} of {pr['changed_files']} files. "
                     f"Changed files without a text patch · {unavailable}.")
    parts += ["", "Text checks cover only added lines visible in GitHub patches. These notes never block a merge."]
    return "\n".join(parts)


def api(path, method="GET", body=None):
    cmd = ["gh", "api", "--method", method, f"repos/{os.environ['GITHUB_REPOSITORY']}/{path}"]
    if body is not None:
        cmd += ["--input", "-"]
    response = subprocess.run(cmd, input=json.dumps({"body": body}) if body else None,
                              text=True, stdout=subprocess.PIPE, check=True)
    return json.loads(response.stdout)


def pages(path, limit):
    for page in range(1, limit + 1):
        batch = api(f"{path}?per_page=100&page={page}")
        yield from batch
        if len(batch) < 100:
            return
    if "comments" in path:
        raise RuntimeError("Too many comments to safely identify the previous report")


def review_status(run):
    link = f"https://github.com/{os.environ['GITHUB_REPOSITORY']}/actions/runs/{int(run['id'])}"
    if run["conclusion"] == "success":
        return f"[Passed]({link}) · No new advisory matches reported."
    if run["conclusion"] == "failure":
        return f"[Did not pass]({link}) · Check the advisory details or job error before merging."
    return f"[No completed result]({link}) · Review the required job."


def matches(pr, run):
    head = pr["head"]
    return (pr["state"] == "open" and pr["base"]["ref"] == "main"
            and head["sha"] == run["head_sha"] and head["ref"] == run["head_branch"]
            and head["repo"] and head["repo"]["id"] == run["head_repository"]["id"])


def publish(number, run):
    path = f"pulls/{number}"
    pr = api(path)
    if not matches(pr, run):
        print(f"Skipping stale or unrelated PR #{number}.")
        return
    files = list(pages(path + "/files", 10))
    body = render(pr, files, review_status(run))
    previous = next((c for c in pages(f"issues/{number}/comments", 30)
                     if c["user"]["login"] == "github-actions[bot]" and c["body"].startswith(MARKER)), None)
    # A new push can arrive while the paginated diff is being read.
    latest = api(path)
    if not matches(latest, run) or latest["base"]["sha"] != pr["base"]["sha"]:
        return
    if previous is None:
        api(f"issues/{number}/comments", "POST", body)
    elif previous["body"] != body:
        api(f"issues/comments/{int(previous['id'])}", "PATCH", body)


def main(event):
    run = event["workflow_run"]
    if not run.get("head_repository") or not run.get("head_branch"):
        print("The source branch is unavailable.")
        return
    pulls = run.get("pull_requests")
    if not pulls:
        # GitHub may omit PR numbers, especially on runs from forks.
        owner = run["head_repository"]["full_name"].split("/", 1)[0]
        query = urlencode({"base": "main", "state": "open", "head": f"{owner}:{run['head_branch']}"})
        pulls = api(f"pulls?{query}")
    if not pulls:
        print("No open pull request matches this branch.")
    for pull in pulls:
        publish(int(pull["number"]), run)


if __name__ == "__main__":
    main(json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text()))
