"""Compare the desktop fallback with official Markdown during upstream review."""

from datetime import datetime, time, timedelta
from pathlib import Path
import json
import re
from urllib.request import urlopen
from zoneinfo import ZoneInfo


TABLE = Path(__file__).resolve().parents[2] / "apps/decodex-client/src/composer/options/speed/official-rates.json"


def section(url, start, end):
    with urlopen(url, timeout=30) as response:
        text = response.read().decode()
    _, heading, body = text.partition(f"\n## {start}\n")
    body, tail, _ = body.partition(f"\n## {end}\n")
    if not heading or not tail:
        raise ValueError(f"Cannot identify {start} in {url}")
    return body


def rows(text):
    result = {}
    header = False
    for line in text.splitlines():
        if not line.startswith("|"):
            continue
        models, included, credits = (cell.strip() for cell in line.strip("|").split("|"))
        if models == "Model":
            header = True
            if (included, credits) != ("Included usage", "Credits / PAYG"):
                raise ValueError("Review the pricing columns")
            continue
        if models.startswith("---"):
            continue
        for model in re.split(r"<br\s*/?>", models):
            key = model.strip().lower().replace(" ", "-")
            if key in result:
                raise ValueError(f"Duplicate price for {key}")
            result[key] = (included, credits.replace("\\*", "*"))
    if not header or not result:
        raise ValueError("No pricing rows found")
    return result


def check(data, pricing, speed):
    fast, ultra = pricing.split("\nUltrafast\n")
    problems = []
    for tier, text in (("priority", fast), ("ultrafast", ultra)):
        actual = rows(text)
        expected = {}
        for row in data[tier]:
            credits = f"{row['credits']}x"
            if "eligible_credits" in row:
                credits = f"{row['eligible_credits']}x* / {credits}"
            for model in row["models"]:
                if model in expected:
                    raise ValueError(f"Duplicate {tier} rate for {model}")
                expected[model] = (f"{row['included']}x", credits)
        for model in sorted(actual.keys() | expected.keys()):
            if actual.get(model) != expected.get(model):
                problems.append(f"{tier} {model}: table {expected.get(model)}, published {actual.get(model)}")

    # Compare dates within their own offer. The maintainer verifies eligibility.
    for field, text in (("business_fast_until", fast), ("eligible_credits_until", ultra)):
        text = " ".join(text.split())
        if field not in data:
            promo = field == "eligible_credits_until" and any(
                "eligible_credits" in row for row in data["ultrafast"]
            )
            if "through " in text or promo:
                problems.append(f"Review the missing {field} and its plan conditions")
            continue
        end = datetime.fromisoformat(data[field]).astimezone(ZoneInfo("America/Los_Angeles"))
        last_day = (end - timedelta(days=1)).strftime("%B %d, %Y").replace(" 0", " ")
        if end.time() != time() or "the Standard rate through " + last_day not in text:
            problems.append(f"Review {field} and its plan conditions")

    # Bind a published ceiling to the models in the same claim, never to adjacent prose.
    expected = {
        model: str(row["max_speed"])
        for row in data["ultrafast"] if "max_speed" in row
        for model in row["models"]
    }
    published = {}
    for sentence in re.split(r"\.\s+", " ".join(speed.split())):
        claim = re.search(r"generates tokens at up to ([\w.]+) times", sentence)
        if claim:
            number = claim[1]
            for name in re.findall(r"GPT-[\d.]+ \w+", sentence[:claim.start()]):
                published[name.lower().replace(" ", "-")] = "8" if number == "eight" else number
    if expected != published:
        problems.append(f"Review generation limits: table {expected}, published {published}")
    return problems


if __name__ == "__main__":
    data = json.loads(TABLE.read_text())
    pricing = section(data["pricing"], "Speed multipliers", "Token rates")
    speed = section(data["speed"], "Fast mode", "Codex CLI controls")
    errors = check(data, pricing, speed)
    if errors:
        raise SystemExit("\n".join(errors))
    print("Published usage rows, offer dates and generation limits match. "
          "Check model and plan scope in the source text.")
