"""Finta app Claude per il selftest: usa il server MCP `chrust` scritto nella sua configurazione.

    app_claude_finta.py <configurazione> <chiamate.json> <risposte.txt>

Chiamate: [["read_page", {}], ...]; con "annulla" in fondo la chiamata si annulla dopo un secondo.
Un `ref` scritto "@Nome" diventa il numero dell'elemento con quel nome nell'ultima pagina letta.
"""

import json
import re
import subprocess
import sys
import time


def main():
    config, calls, out = sys.argv[1:]
    server = json.load(open(config, encoding="utf-8"))["mcpServers"]["chrust"]
    bridge = subprocess.Popen(
        [server["command"], *server["args"]],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8",
    )

    def send(**m):
        bridge.stdin.write(json.dumps({"jsonrpc": "2.0", **m}) + "\n")
        bridge.stdin.flush()

    def answer(n):
        while True:
            r = json.loads(bridge.stdout.readline())
            if "id" in r:
                assert r["id"] == n, r
                return r["result"]

    send(id=0, method="initialize", params={"protocolVersion": "2025-11-25"})
    assert "allow_site prima non serve" in answer(0)["instructions"]
    send(method="notifications/initialized")
    page = near = ""
    with open(out, "w", encoding="utf-8") as f:
        for n, (tool, given, *cancel) in enumerate(json.load(open(calls, encoding="utf-8")), 1):
            ref = given.get("ref")
            if isinstance(ref, str):
                found = re.search(r'\[(\d+) \w+ "' + re.escape(ref[1:]), page)
                given["ref"] = int(found.group(1)) if found else 0
            if given.get("context") == "@":
                given["context"] = near
            send(id=n, method="tools/call", params={
                "name": tool, "arguments": given, "_meta": {"progressToken": n}})
            if cancel:
                time.sleep(1)
                send(method="notifications/cancelled", params={"requestId": n})
                text = "ANNULLATA"
            else:
                r = answer(n)
                text = r["content"][0]["text"]
                found = re.search(r'context "([^"]*)"', text)
                near = found.group(1) if found else near
                if tool == "read_page" and not r["isError"]:
                    page = text
                text = ("NO " if r["isError"] else "SI ") + text
            print(json.dumps(text), file=f, flush=True)
    bridge.stdin.close()
    bridge.wait(10)


main()
