"""Finto Claude Code per il selftest: stesso formato di righe della versione 2.1.351, nessuna rete.

Il messaggio della persona e' un elenco JSON di strumenti da chiamare: [["read_page", {}], ...].
Li chiama davvero, attraverso il ponte MCP indicato da `--mcp-config`. Un `ref` scritto come
"@Nome" diventa il numero dell'elemento con quel nome nell'ultima pagina letta.
"""

import json
import os
import re
import subprocess
import sys

for stream in (sys.stdin, sys.stdout):
    stream.reconfigure(encoding="utf-8")


def say(**v):
    print(json.dumps(v, ensure_ascii=False), flush=True)


def text(t):
    say(type="assistant", message={"content": [{"type": "text", "text": t}]})


def registry(args):
    """`claude mcp add|remove --scope user`, nella sola cartella di prova."""
    file = os.path.join(os.environ["CLAUDE_CONFIG_DIR"], ".claude.json")
    data = json.load(open(file, encoding="utf-8")) if os.path.exists(file) else {}
    servers = data.setdefault("mcpServers", {})
    if args[0] == "remove":
        assert args == ["remove", "chrust", "--scope", "user"], args
        if not servers.pop("chrust", None):
            sys.exit("No MCP server named chrust")
    else:
        assert args[:5] == ["add", "--scope", "user", "chrust", "--"], args
        assert "chrust" not in servers
        servers["chrust"] = {"type": "stdio", "command": args[5], "args": args[6:], "env": {}}
    json.dump(data, open(file, "w", encoding="utf-8"))


def main():
    args = sys.argv[1:]
    if args[:2] == ["auth", "status"]:
        print(json.dumps({"loggedIn": True}))
        return
    if args[:1] == ["mcp"]:
        registry(args[1:])
        return
    # le protezioni che Chrust deve sempre chiedere
    for flag in ("--restricted", "--strict-mcp-config", "--disable-slash-commands"):
        assert flag in args, flag
    assert args[args.index("--tools") + 1] == "", "strumenti propri"
    assert args[args.index("--permission-mode") + 1] == "dontAsk"
    config = json.load(open(args[args.index("--mcp-config") + 1], encoding="utf-8"))
    server = config["mcpServers"]["chrust"]
    bridge = subprocess.Popen(
        [server["command"], *server["args"]],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, encoding="utf-8",
    )
    count = 0

    def rpc(method, params):
        nonlocal count
        count += 1
        bridge.stdin.write(json.dumps({"jsonrpc": "2.0", "id": count, "method": method, "params": params}) + "\n")
        bridge.stdin.flush()
        reply = json.loads(bridge.stdout.readline())
        assert reply["id"] == count
        return reply["result"]

    assert rpc("initialize", {"protocolVersion": "2025-06-18"})["serverInfo"]["name"] == "chrust"
    names = {t["name"] for t in rpc("tools/list", {})["tools"]}
    say(type="system", subtype="init", session_id="prova", tools=[])
    page = near = ""
    for line in sys.stdin:
        m = json.loads(line)
        if m["type"] != "user":
            continue
        for tool, given in json.loads(m["message"]["content"][-1]["text"]):
            assert tool in names, tool
            ref = given.get("ref")
            if isinstance(ref, str) and ref.startswith("@"):
                found = re.search(r'\[(\d+) \w+ "' + re.escape(ref[1:]), page)
                given["ref"] = int(found.group(1)) if found else 0
            if given.get("context") == "@":
                given["context"] = near
            say(type="assistant", message={"content": [
                {"type": "tool_use", "name": "mcp__chrust__" + tool, "input": given}]})
            r = rpc("tools/call", {"name": tool, "arguments": given})
            answer = r["content"][0]["text"]
            found = re.search(r'context "([^"]*)"', answer)
            near = found.group(1) if found else near
            if tool == "read_page" and not r["isError"]:
                page = answer
            text(("NO " if r["isError"] else "SI ") + tool + ": " + answer)
        say(type="stream_event", event={"delta": {"type": "text_delta", "text": "fi"}})
        text("fine")
        say(type="result", subtype="success", is_error=False, result="fine")


main()
