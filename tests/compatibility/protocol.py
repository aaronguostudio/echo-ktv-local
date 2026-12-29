# /// script
# requires-python = ">=3.12,<3.13"
# dependencies = ["openapi-spec-validator==0.7.2", "jsonschema==4.25.1", "PyYAML==6.0.2"]
# ///
"""Catch incompatible payloads or a broken reference in the public playback API."""
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

from jsonschema import Draft202012Validator
from openapi_spec_validator import validate
from referencing import Registry
from referencing.jsonschema import DRAFT202012
import yaml

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "contracts"))
from room_fixture import A, B, Host, NATIVE, ROOT, request, seed, started

SPEC = ROOT / "protocol/openapi.yaml"


def load_contract():
    spec = yaml.safe_load(SPEC.read_text())
    validate(spec, base_uri=SPEC.as_uri())
    registry = Registry().with_resource(SPEC.as_uri(), DRAFT202012.create_resource(spec))
    for path in SPEC.with_name("schemas").glob("*.json"):
        data = json.loads(path.read_text())
        Draft202012Validator.check_schema(data)
        registry = registry.with_resource(path.as_uri(), DRAFT202012.create_resource(data))

    def check(path, method, data, status="200"):
        pointer = path.replace("/", "~1")
        section = "requestBody" if status is None else "responses/" + status
        ref = f"{SPEC.as_uri()}#/paths/{pointer}/{method}/{section}/content/application~1json/schema"
        Draft202012Validator({"$ref": ref}, registry=registry).validate(data)
    return check


def exercise(program, check):
    with TemporaryDirectory() as folder:
        host = Host(folder, program)
        seed(host.media)
        with started(host):
            def call(path, body=None, status=200):
                endpoint = "/api/" + path.split("?")[0]
                if path.startswith("lyrics/"):
                    endpoint = "/api/lyrics/{id}"
                if body is not None:
                    check(endpoint, "post", body, None)
                result = host.get(path, body, status)
                check(endpoint, "get" if body is None else "post", result, str(status))
                return result

            call("capabilities")
            assert call("state")["current"] is None
            assert len(call("library")["items"]) == 3
            assert call("search?q=starry")["local"] == ["echo0000002"]
            call("prepare", {"source": "practice", "id": "EchoTrial01"})
            call("command", {"action": "add", "id": A})
            queued = call("command", {"action": "add", "id": B})
            key = queued["current"]["key"]
            # A passive screen must not inherit control or the current display's playback state.
            active = call("screen", {"screen": "tv_a", "join": True})
            assert active["master"] and active["current"]["key"] == key
            assert active["next"]["id"] == B
            passive = call("screen", {"screen": "tv_b", "join": True})
            assert not passive["master"] and "current" not in passive
            heartbeat = {"screen": "tv_a", "key": key, "seq": active["seq"],
                         "health": "playing", "pos": 4.5}
            assert call("screen", heartbeat)["pos"] == 4.5
            assert call("lyrics/" + A)["lines"][0]["text"] == "Start"
            assert request(host.port, f"/media/{A}/instrumental", status=206,
                           headers={"Range": "bytes=0-4"}, raw=True) == b"local"
            call("command", {"action": "pause", "key": key, "value": True})
            call("command", {"action": "skip", "key": key})
            call("command", {"action": "skip", "key": key}, 409)
            assert call("state")["current"]["id"] == B
            # A failed volume control and a storage outage must have distinct responses.
            host.command("volume", 400, value=1.1)
            host.media.rename(host.root / "disconnected")
            assert call("state", status=503)["code"] == "storage_offline"
            call("capabilities")
        print("PASS playback API, primary and passive screens, stale input and drive loss", program.name)


if __name__ == "__main__":
    check = load_contract()
    for executable in (ROOT / "servers/python/home.py", NATIVE):
        exercise(executable, check)
