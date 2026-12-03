#!/usr/bin/env python3
"""Mock of the Anthropic Messages API for testing the AI-OS agent loop in QEMU.

Plays a scripted 3-round tool-use conversation and validates what the OS
sends: headers, model, tools, role alternation, and that assistant content
(including the thinking block signature) is echoed back unchanged.

  tools/mock_claude.py --port 8765 --report build/test/mock-report.json
"""
import argparse
import json
import time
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
        if {t["name"] for t in req.get("tools", [])} != {"get_self_model", "get_telemetry", "run_benchmark", "run_experiment", "set_tunable", "read_log", "list_files", "read_file", "write_file", "open_app", "read_web_page"}:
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
        elif rounds == 2:
            res = tool_results[0]["content"] if tool_results else ""
            if "ok:" not in res:
                problems.append(f"set_tunable did not succeed: {res}")
            out = reply([THINK, {"type": "tool_use", "id": "toolu_3", "name": "write_file",
                                 "input": {"path": "/notes/power.txt", "content": "Timer: 100 Hz\nwhy: fewer wakeups", "create_folders": True}}], "tool_use")
        elif rounds == 3:
            res = tool_results[0]["content"] if tool_results else ""
            if "saved /notes/power.txt" not in res or tool_results[0].get("is_error"):
                problems.append(f"write_file failed: {res}")
            out = reply([THINK, {"type": "tool_use", "id": "toolu_4", "name": "read_file", "input": {"path": "/notes/power.txt"}}], "tool_use")
        else:
            res = tool_results[0]["content"] if tool_results else ""
            if res != "Timer: 100 Hz\nwhy: fewer wakeups":
                problems.append(f"read_file returned {res!r}")
            out = reply([THINK, {"type": "text", "text": "Done. **Timer** lowered to 100 Hz:\n- 60% fewer wakeups\n- input stays instant\n- notes in /notes/power.txt"}], "end_turn")
        if not req.get("stream"):
            problems.append("request was not streaming")
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("transfer-encoding", "chunked")
        self.end_headers()

        def send(obj):
            data = f"event: {obj['type']}\ndata: {json.dumps(obj)}\n\n".encode()
            # split each event across two chunks to exercise reassembly
            for part in (data[:7], data[7:]):
                self.wfile.write(b"%x\r\n" % len(part) + part + b"\r\n")
            self.wfile.flush()

        msg = dict(out, content=[], stop_reason=None)
        send({"type": "message_start", "message": msg})
        for i, blk in enumerate(out["content"]):
            if blk["type"] == "thinking":
                send({"type": "content_block_start", "index": i, "content_block": {"type": "thinking", "thinking": "", "signature": ""}})
                sig = blk["signature"]
                send({"type": "content_block_delta", "index": i, "delta": {"type": "signature_delta", "signature": sig[:5]}})
                send({"type": "content_block_delta", "index": i, "delta": {"type": "signature_delta", "signature": sig[5:]}})
            elif blk["type"] == "text":
                send({"type": "content_block_start", "index": i, "content_block": {"type": "text", "text": ""}})
                t = blk["text"]
                for k in range(0, len(t), 12):
                    send({"type": "content_block_delta", "index": i, "delta": {"type": "text_delta", "text": t[k:k + 12]}})
                    time.sleep(0.05)
            elif blk["type"] == "tool_use":
                send({"type": "content_block_start", "index": i, "content_block": {"type": "tool_use", "id": blk["id"], "name": blk["name"], "input": {}}})
                js = json.dumps(blk["input"])
                for k in range(0, len(js), 9):
                    send({"type": "content_block_delta", "index": i, "delta": {"type": "input_json_delta", "partial_json": js[k:k + 9]}})
            send({"type": "content_block_stop", "index": i})
        send({"type": "message_delta", "delta": {"stop_reason": out["stop_reason"], "stop_details": None}, "usage": {"output_tokens": 42}})
        send({"type": "message_stop"})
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
