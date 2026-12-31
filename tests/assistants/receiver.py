"""Trusted assistant fixture. Only boolean observations leave the test profile."""
import json
import os
from pathlib import Path
import sys


def main():
    text = sys.stdin.read()
    if sys.argv[1] == "waiting":
        import time
        print("```sh\necho incomplete", flush=True)
        (Path(os.environ["NUS_ASSISTANT_FIXTURE"]).parent / "waiting").touch()
        time.sleep(6)
        raise AssertionError("The local command was not stopped")
    if sys.argv[1] == "work":
        assert "Question: check" in text
        assert Path.cwd().resolve() != Path(os.environ["NUS_ASSISTANT_FIXTURE"]).resolve()
        assert not Path("mine.txt").exists()
        assert int(os.environ["NUS_TEST_PORT"]) > 0
        fee = Path("fee.txt")
        assert fee.read_text() == "8\n"
        fee.write_text("0\n")
        print("Pickup is free in the copy.")
        return
    checks = {key: value in text for key, value in {
        "question": "Question: check",
        "page_marker": "cobalt kestrel",
        "page_title": "Checkout fixture",
        "left_marker": "marigold left",
        "right_marker": "saffron right",
        "draft_included": "orchid draft",
    }.items()}
    target = Path(sys.argv[1])
    temp = target.with_suffix(".tmp")
    temp.write_text(json.dumps(checks,indent=2))
    temp.replace(target)
    print("Page text received." if checks["page_marker"] else "No page text received.")


if __name__ == "__main__":
    main()
