"""Owner-side scoring of anonymized first attempts. No questions or expected answers."""
import json
import sys


def score(rows):
    results = {}
    for row in rows:
        if (type(row) is not list or len(row) != 5
                or any(type(n) is not int for n in row)):
            raise ValueError
        group, family, variant, attempt, passed = row
        key = group, family, variant
        if (group not in range(1, 6) or family not in range(1, 9)
                or variant not in range(1, 4) or key in results
                or attempt != 1 or passed not in (0, 1)):
            raise ValueError
        results[key] = passed
    if len(results) != 120:
        raise ValueError
    counts = [sum(all(results[g, f, v] for v in range(1, 4)) for f in range(1, 9))
              for g in range(1, 6)]
    return counts, min(counts) >= 7 and sum(counts) >= 38


def self_test():
    rows = [[g, f, v, 1, 1] for g in range(1, 6) for f in range(1, 9) for v in range(1, 4)]
    assert score(rows) == ([8] * 5, True)
    rows[0][-1] = rows[1][-1] = rows[24][-1] = 0
    assert score(rows) == ([7, 7, 8, 8, 8], True)
    rows[24][-1], rows[3][-1] = 1, 0
    assert score(rows) == ([6, 8, 8, 8, 8], False)
    for invalid in [rows[:-1], rows + rows[:1], [[1, 1, 1, 2, 1]] + rows[1:]]:
        try:
            score(invalid)
        except ValueError:
            continue
        raise AssertionError


if __name__ == "__main__":
    if sys.argv[1:] == ["--self-test"] and __debug__:
        self_test()
        sys.exit(0)
    try:
        with open(".private/rc10-first-attempts.jsonl", encoding="utf-8") as file:
            groups, ok = score(json.loads(line) for line in file)
    except (OSError, ValueError, RecursionError):
        sys.exit("Family score unavailable: missing or invalid first attempts")
    print(f"families={sum(groups)}/40 groups={groups} family_threshold={ok}")
    sys.exit(0 if ok else 1)
