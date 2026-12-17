"""Check actual Relay <-> test peer traffic against a pinned, offline schema."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from jsonschema import Draft7Validator

from pin import HERE, MANIFEST, METHODS, SCHEMA, digest


def require(condition, message):
    if not condition:
        raise ValueError(message)


class Exchange:
    def __init__(self):
        pin = json.loads(MANIFEST.read_bytes())
        require(pin["schema"] == digest(SCHEMA) and pin["methods"] == digest(METHODS),
                "Schema or method mapping changed. Regenerate with pin.py")
        self.methods = json.loads(METHODS.read_bytes())
        self.definitions = json.loads(SCHEMA.read_bytes())["definitions"]
        self.branches = {}
        for group in self.methods:
            # Select by method for precise field errors, keeping shared envelope rules.
            envelope = self.definitions[group].copy()
            for branch in envelope.pop("oneOf"):
                method = branch["properties"]["method"]["enum"][0]
                self.branches[group, method] = {"allOf": [envelope, branch]}
        self.pending = {}
        self.seen = set()

    def check(self, method, schema, message):
        if isinstance(schema, str):
            schema = {"$ref": "#/definitions/" + schema}
        validator = Draft7Validator({"definitions": self.definitions, **schema})
        error = next(validator.iter_errors(message), None)
        if error:
            raise ValueError(f"{method} {error.json_path} {error.message}")

    def frame(self, side, obj):
        require(isinstance(obj, dict) and side in ("Server", "Client"), "Bad envelope")
        if "method" in obj:
            method = obj["method"]
            require(isinstance(method, str), "Expected string $.method")
            group = side + ("Request" if "id" in obj else "Notification")
            require((group, method) in self.branches, f"Unmapped {group} $.method {method}")
            require(not ({"result", "error"} & obj.keys()), f"{method} unexpected reply fields")
            self.check(method, self.branches[group, method], obj)
            if "id" in obj:
                key = side, obj["id"]
                require(key not in self.pending, f"{method} duplicate $.id")
                self.pending[key] = method, self.methods[group][method]
            self.seen.add(method)
        else:
            key = ("Client" if side == "Server" else "Server"), obj.get("id")
            require(key in self.pending, f"{side} unmatched $.id")
            method, result = self.pending.pop(key)
            require(("result" in obj) != ("error" in obj), f"{method} expected result or error")
            if "error" in obj:
                self.check(method, "JSONRPCError", obj)
            else:
                self.check(method, "JSONRPCResponse", obj)
                self.check(method, result, obj["result"])

    def verify_faults(self):
        for case in json.loads((HERE / "faults.json").read_bytes()):
            sender = case["sender"]
            message = case["message"]
            if "result" in case:
                # A malformed result still needs a valid request for correlation.
                self.frame(sender, message)
                sender = "Client" if sender == "Server" else "Server"
                message = {"id": message["id"], "result": case["result"]}
            try:
                self.frame(sender, message)
            except ValueError as error:
                require(case["expected"] in str(error), str(error))
                print("Expected rejection", error)
            else:
                raise ValueError(f"{case['message']['method']} accepted malformed frame")
        self.seen.clear()


def main():
    exchange = Exchange()
    exchange.verify_faults()
    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / "capture.jsonl"
        run = subprocess.run([sys.argv[1], "schemaReplay"],
                             env={**os.environ, "RELAY_TEST_CAPTURE": str(path)})
        frames = path.read_bytes().splitlines() if path.exists() else []
    for number, frame in enumerate(frames, 1):
        try:
            exchange.frame(*json.loads(frame))
        except ValueError as error:
            raise ValueError(f"Frame {number} {error}") from None
    run.check_returncode()
    require(not exchange.pending, "Missing responses")
    required = {"initialize", "initialized", "account/read", "thread/start", "thread/started",
                "turn/start", "turn/started", "item/started", "item/completed", "turn/completed",
                "item/agentMessage/delta", "item/commandExecution/requestApproval"}
    require(required <= exchange.seen, f"Missing traffic {required - exchange.seen}")
    print(f"Validated {len(frames)} frames in both directions")


if __name__ == "__main__":
    main()
