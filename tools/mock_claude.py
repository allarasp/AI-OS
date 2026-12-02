#!/usr/bin/env python3
"""Mock of the Anthropic Messages API for testing the AI-OS agent loop in QEMU.

Plays a scripted 3-round tool-use conversation and validates what the OS
sends: headers, model, tools, role alternation, and that assistant content
(including the thinking block signature) is echoed back unchanged.

  tools/mock_claude.py --port 8765 --report build/test/mock-report.json
"""
import argparse
import json
from http.server import BaseHTTPRequestHandler, HTTPServer

THINK = {"type": "thinking", "thinking": "", "signature": "sig-ABC123+/=="}
problems = []
log = []


def reply(content, stop):
    return {
        "id": "msg_mock", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
        "content": content, "stop_reason": stop, "stop_details": None,
        "usage": {"input_tokens": 100, "output_tokens": 42},
    }


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("content-length", 0)))
        for h, want in (("x-api-key", None), ("anthropic-version", "2026-10-21"), ("content-type", "application/json")):
            v = self.headers.get(h)
            if v is None or (want and v != want):
                problems.append(f"header {h}={v!r}")
        try:
            req = json.loads(body)
        except Exception as e:  # noqa: BLE001
            problems.append(f"invalid JSON body: {e}")
            self.send_response(400)
            self.end_headers()
            return
        msgs = req["messages"]
        roles = [m["role"] for m in msgs]
        for a, b in zip(roles, roles[1:]):
            if a == b:
                problems.append(f"roles not alternating: {roles}")
        if req.get("model") != "claude-opus-5-5":
            problems.append(f"model {req.get('model')}")
        if {t["name"] for t in req.get("tools", [])} != {"get_self_model", "get_telemetry", "run_benchmark", "run_experiment", "set_tunable", "read_log"}:
            problems.append("tool set differs")
        for m in msgs:
            if m["role"] == "assistant" and m["content"][0] != THINK:
                problems.append(f"thinking block not echoed verbatim: {m['content'][0]}")
        tool_results = [c for c in (msgs[-1]["content"] if isinstance(msgs[-1]["content"], list) else []) if c.get("type") == "tool_result"]
        rounds = sum(1 for r in roles if r == "assistant")
        log.append({"round": rounds, "roles": roles, "tool_results": tool_results})
        if rounds == 0:
            first = msgs[0]["content"]
            if "self-model" not in first or '"tunables"' not in first:
                problems.append("first user turn lacks the self-model")
            out = reply([THINK, {"type": "text", "text": "Let me look at the timer load first."},
                         {"type": "tool_use", "id": "toolu_1", "name": "get_telemetry", "input": {"samples": 5}}], "tool_use")
        elif rounds == 1:
            if not tool_results or tool_results[0]["tool_use_id"] != "toolu_1":
                problems.append("missing tool_result for toolu_1")
            out = reply([THINK, {"type": "tool_use", "id": "toolu_2", "name": "set_tunable",
                                 "input": {"key": "sched.tick_hz", "value": 100, "reason": "input is IRQ-driven; fewer wakeups"}}], "tool_use")
        else:
            res = tool_results[0]["content"] if tool_results else ""
            if "ok:" not in res:
                problems.append(f"set_tunable did not succeed: {res}")
            out = reply([THINK, {"type": "text", "text": "Done. **Timer** lowered to 100 Hz:\n- 60% fewer wakeups\n- input stays instant"}], "end_turn")
        data = json.dumps(out).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("transfer-encoding", "chunked")
        self.end_headers()
        # send in two chunks to exercise the chunked decoder
        for part in (data[:50], data[50:]):
            self.wfile.write(b"%x\r\n" % len(part) + part + b"\r\n")
        self.wfile.write(b"0\r\n\r\n")
        with open(self.server.report, "w") as f:
            json.dump({"rounds": len(log), "problems": problems, "log": log}, f, indent=1)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, default=8765)
    ap.add_argument("--report", default="build/test/mock-report.json")
    a = ap.parse_args()
    s = HTTPServer(("127.0.0.1", a.port), H)
    s.report = a.report
    s.serve_forever()
