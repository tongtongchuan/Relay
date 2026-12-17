"""Regenerate the used part of the app-server schema from an isolated CLI."""

import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
METHODS = HERE / "methods.json"
SCHEMA = HERE / "schema.json"
MANIFEST = HERE / "manifest.json"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def subset(source):
    definitions = source["definitions"]
    selected = {}
    pending = {"JSONRPCError", "JSONRPCResponse"}
    for group, methods in json.loads(METHODS.read_text()).items():
        branches = definitions[group]["oneOf"]
        by_method = {b["properties"]["method"]["enum"][0]: b for b in branches}
        selected[group] = {**definitions[group], "oneOf": [by_method[m] for m in methods]}
        if isinstance(methods, dict):
            pending.update(methods.values())

    def references(node):
        if isinstance(node, list):
            for value in node:
                references(value)
        elif isinstance(node, dict):
            for key, value in node.items():
                if key == "$ref":
                    pending.add(value.removeprefix("#/definitions/"))
                else:
                    references(value)

    references(selected)
    visited = set()
    while pending:
        path = pending.pop()
        if path in visited:
            continue
        visited.add(path)
        dest, src = selected, definitions
        *prefix, key = path.split("/")
        for name in prefix:
            dest, src = dest.setdefault(name, {}), src[name]
        dest[key] = src[key]
        references(src[key])
    return {"$schema": source["$schema"], "definitions": selected}


def main():
    with tempfile.TemporaryDirectory() as tmp:
        env = {**os.environ, "HOME": tmp, "CODEX_HOME": tmp, "XDG_CONFIG_HOME": tmp}
        version = subprocess.check_output(["codex", "--version"], env=env, text=True).strip()
        command = ["codex", "app-server", "generate-json-schema", "--out", "schema"]
        subprocess.run(command, cwd=tmp, env=env, check=True)
        bundle = Path(tmp) / "schema/codex_app_server_protocol.schemas.json"
        used = subset(json.loads(bundle.read_bytes()))
        SCHEMA.write_text(json.dumps(used, indent=2, sort_keys=True) + "\n")
        manifest = dict(cli=version, command=" ".join(command), bundle=digest(bundle),
                        methods=digest(METHODS), schema=digest(SCHEMA))
        MANIFEST.write_text(json.dumps(manifest, indent=2) + "\n")


if __name__ == "__main__":
    main()
