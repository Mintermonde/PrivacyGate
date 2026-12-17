"""Offline check of the four open Polza tasks. Print counts only."""
import hashlib
import json
import os
import re
import sys


def check():
    seen = set()
    attempts = pairs = incomplete = 0
    for folder in os.scandir(".private"):
        if not re.fullmatch(r"rc9-[0-9a-f-]{36}", folder.name) or not folder.is_dir(follow_symlinks=False):
            continue
        path = os.path.join(folder.path, "audit.jsonl")
        if not os.path.isfile(path):
            continue
        pending = {}
        with open(path, "rb") as stream:
            for line in stream:
                event = json.loads(line)
                if event["provider"] != "polza":
                    continue
                assert event["destination"] == "https://polza.ai/api/v1/chat/completions"
                key = event["audit_id"]
                if event["delivery_status"] != "attempted":
                    assert pending.pop(key) == event["request_id"] and event["request_body"] is None
                    assert event["delivery_status"] == "failed" or (
                        event["delivery_status"] == "received" and event["http_status"] == 200)
                    pairs += 1
                    continue
                assert key not in seen and event["method"] == "POST" and event["privacy_decision"] == "allowed"
                seen.add(key)
                pending[key] = event["request_id"]
                wire = line.split(b'"request_body":', 1)[1].rsplit(b',"http_status":', 1)[0]
                assert wire.isascii() and len(wire) <= 4096 and hashlib.sha256(wire).hexdigest() == event["payload_sha256"]
                body = json.loads(wire)
                assert body == event["request_body"] and body["model"] == "qwen/qwen4-35b-a3b"
                assert set(body) <= {"model", "store", "temperature", "reasoning", "provider",
                                     "max_tokens", "messages", "response_format"}
                assert body["provider"]["only"] == ["chutes/fp4"] and body["provider"]["allow_fallbacks"] is False
                assert body["provider"]["max_price"] == {"prompt": 5, "completion": 40, "request": 0}
                assert body["reasoning"] == {"effort": "none"} and body["response_format"]["type"] == "json_schema"
                assert body["store"] is False and body["max_tokens"] == 960
                assert not re.search(rb"authorization|api_key|[0-9]{4}|[@%]", wire, re.I)
                system, user = body["messages"]
                assert set(system) == set(user) == {"role", "content"}
                assert system["role"] == "system" and user["role"] == "user"
                assert re.fullmatch(
                    r"period=A;goals=(?:revenue,cost,profit,margin|margin);changes=none"
                    r"|period=A;goals=profit,margin;changes=revenue:down:X;cost:(?:down|up):Y;"
                    r"|observed;gross_margin=positive|projected;gross_profit=down;gross_margin=(?:up|down)",
                    user["content"])
                attempts += 1
        incomplete += len(pending)
    slots = sum(1 for f in os.scandir(".private/rc9-budget") if f.name.startswith("slot-"))
    print(f"verified_bodies={attempts} pairs={pairs} incomplete={incomplete} slots={slots}")
    return 0 < attempts == pairs == slots <= 40 and not incomplete


if __name__ == "__main__":
    try:
        ok = __debug__ and check()
    except Exception:
        print("Audit verification failed")
        ok = False
    sys.exit(0 if ok else 1)
