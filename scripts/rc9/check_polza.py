"""Offline check of the four open Polza tasks. Print counts only."""
import hashlib
import json
import os
import re
import sys


# Public system prompts and sorted schemas from the RC.9 prototype sources.
PLAN = "c5cc8b953e07fdeaddb5a3359faa334d602489de2931106e8a80da89fd9e9e86"
GRAPH = "27872dd5c51d2347583cbcc76ae7d02bf775058a5a103ad7e8e18c0c5802efe9"
OLD = "0bd4b996dd35b22ce15afb6e4c40b605373d31d400195d3ec430d9e4be796961"
OBSERVED = "0897af280234b56d1fc0a122e12e5b3f66e858bdf32e453d7c47498e96a97a00"
PROJECTED = "04372c1ab1272226840ee38231215dc15fc9090996c04ec73f2952f8bd0fdf55"
ANALYSTS = {
    "d0444832b9f261bf6f009d13083264e803db0f9b149f12221792a7aca12df06c": (OLD, OLD),
    "51ee8241a3b0bfac87079b5f0e8cf4f126e29e2d4111f66baf2142bd7762a47e": (OLD, OLD),
    "628dd662e34d84136a3e7f40b3abba9045584724523c5153999527289b9f8e92": (OBSERVED, PROJECTED),
    "ef9b6b83327910bb3db2772e97d4e462c02129a274073f2db082f8ccfcf1d5e7": (OBSERVED, PROJECTED),
}


def unique(fields):
    obj = dict(fields)
    if len(fields) != len(obj):
        raise ValueError
    return obj


def check():
    seen = set()
    requests = set()
    disclosures = set()
    attempts = pairs = incomplete = 0
    for folder in os.scandir(".private"):
        if not re.fullmatch(r"rc9-[0-9a-f-]{36}", folder.name) or not folder.is_dir(follow_symlinks=False):
            continue
        path = os.path.join(folder.path, "audit.jsonl")
        if not os.path.isfile(path):
            continue
        pending = {}
        plans = set()
        active = analyst = None
        with open(path, "rb") as stream:
            for line in stream:
                assert line.endswith(b"\n")
                event = json.loads(line, object_pairs_hook=unique)
                if event["provider"] != "polza":
                    assert event["provider"] == "ollama" and not plans
                    assert event["destination"] == "http://127.0.0.1:11434/api/chat"
                    continue
                assert event["destination"] == "https://polza.ai/api/v1/chat/completions"
                key = event["audit_id"]
                if event["delivery_status"] != "attempted":
                    assert pending.pop(key) == event["request_id"] and event["request_body"] is None
                    assert event["delivery_status"] == "failed" or (
                        event["delivery_status"] == "received" and event["http_status"] == 200)
                    pairs += 1
                    if event["delivery_status"] == "failed":
                        active = None
                    continue
                assert not pending and event["request_id"] not in requests
                requests.add(event["request_id"])
                assert key not in seen and event["method"] == "POST" and event["privacy_decision"] == "allowed"
                seen.add(key)
                pending[key] = event["request_id"]
                wire = line.split(b'"request_body":', 1)[1].rsplit(b',"http_status":', 1)[0]
                assert wire.isascii() and len(wire) <= 4096 and hashlib.sha256(wire).hexdigest() == event["payload_sha256"]
                body = json.loads(wire)
                assert json.dumps(body, separators=(",", ":")).encode() == wire
                assert body == event["request_body"] and body["model"] == "qwen/qwen4-35b-a3b"
                assert list(body) == ["model", "store", "temperature", "reasoning", "provider",
                                      "max_tokens", "messages", "response_format"]
                assert body["temperature"] == 0 and type(body["temperature"]) is int
                assert body["provider"] == {"only": ["chutes/fp4"], "allow_fallbacks": False,
                                            "require_parameters": True,
                                            "max_price": {"prompt": 5, "completion": 40, "request": 0}}
                assert body["reasoning"] == {"effort": "none"} and body["response_format"]["type"] == "json_schema"
                assert body["store"] is False and body["max_tokens"] == 960
                assert not re.search(rb"authorization|api_key|[0-9]{4}|[@%]", wire, re.I)
                system, user = body["messages"]
                assert list(system) == list(user) == ["role", "content"]
                assert system["role"] == "system" and user["role"] == "user"
                fmt = body["response_format"]
                spec = fmt["json_schema"]
                assert list(fmt) == ["type", "json_schema"] and list(spec) == ["name", "strict", "schema"]
                assert spec["name"] == "result" and spec["strict"] is True
                prompt = hashlib.sha256(system["content"].encode()).hexdigest()
                schema = hashlib.sha256(json.dumps(spec["schema"], separators=(",", ":")).encode()).hexdigest()
                text = user["content"]
                if prompt == PLAN:
                    assert schema == GRAPH and text not in plans
                    assert re.fullmatch(
                        r"period=A;goals=(?:revenue,cost,profit,margin|margin);changes=none"
                        r"|period=A;goals=profit,margin;changes=revenue:down:X;cost:(?:down|up):Y;", text)
                    plans.add(text)
                    active = text
                else:
                    assert active and (not analyst or analyst == prompt)
                    analyst = prompt
                    projected = not active.endswith("changes=none")
                    assert schema == ANALYSTS[prompt][projected]
                    if projected:
                        assert re.fullmatch("projected;gross_profit=down;gross_margin=(?:up|down)", text)
                    else:
                        assert text == "observed;gross_margin=positive"
                    # The same synthetic scope must never reveal a different comparison on replay.
                    assert all(p != active or t == text for p, t in disclosures)
                    disclosures.add((active, text))
                    active = None
                attempts += 1
        incomplete += len(pending)
    slots = sum(1 for f in os.scandir(".private/rc9-budget") if f.name.startswith("slot-"))
    assert 0 < attempts == pairs + incomplete == slots <= 40
    print(f"integrity=OK verified_bodies={attempts} pairs={pairs} UNKNOWN={incomplete} slots={slots} "
          f"distinct_disclosures={len(disclosures)}")
    return 2 if incomplete else 0


if __name__ == "__main__":
    try:
        status = check() if __debug__ else 1
    except Exception:
        print("Audit verification failed")
        status = 1
    sys.exit(status)
