"""Local peers for the NUS assistant workflow fixtures. No credentials."""
import json
import os
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


class Local(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def respond(self, kind, body):
        data = body.encode()
        self.send_response(200)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        if self.path == "/observed":
            self.server.observed = self.rfile.read(int(self.headers["Content-Length"])).decode()
            self.respond("text/plain", "received")
            self.server.done.set()
            return
        assert self.path == "/v1/chat/completions"
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert body["model"] == "fixture-model"
        prompt = body["messages"][-1]["content"]
        assert "Question: check" in prompt and "orchid draft" not in prompt
        self.respond("application/json", json.dumps({"choices":[{"message":{"content":"Endpoint confirmed."}}]}))

    def do_GET(self):
        if self.path == "/checkout":
            price = int(Path("fee.txt").read_text())
            page = f'<output></output><script>document.querySelector("output").textContent = "Total $" + (32 + {price}); fetch("/observed", {{method:"POST",body:document.querySelector("output").textContent}})</script>'
        else:
            page = "<title>Private assistant view</title><p>Local test</p>"
        self.respond("text/html", page)


def serve(stack, port=0):
    server = stack.enter_context(ThreadingHTTPServer(("127.0.0.1", port), Local))
    worker = threading.Thread(target=server.serve_forever, daemon=True)
    worker.start()
    stack.callback(server.shutdown)
    return "http://127.0.0.1:" + str(server.server_port)


def acp():
    # A complete one-turn ACP test peer that requires the negotiated model.
    option = dict(id="engine", category="model", type="select",
                  options=[dict(value="fast"),dict(value="chosen")])
    for method in ("initialize","session/options","session/new","session/prompt"):
        msg = json.loads(input())
        assert msg["method"] == method
        args = msg["params"]
        if method == "initialize":
            result = dict(protocolVersion=1,agentCapabilities=dict(sessionCapabilities=dict(options={})))
        elif method == "session/options":
            result = dict(configOptions=[dict(option,currentValue="fast")])
        elif method == "session/new":
            assert args["configOptions"] == [dict(configId="engine", value="chosen")]
            assert Path(args["cwd"]).resolve() == Path.cwd().resolve()
            result = dict(sessionId="checkout",configOptions=[dict(option,currentValue="chosen")])
        else:
            assert args["sessionId"] == "checkout" and "Question: check" in args["prompt"][0]["text"]
            assert Path.cwd().resolve() != Path(os.environ["NUS_ASSISTANT_FIXTURE"]).resolve()
            assert not Path("mine.txt").exists()
            Path("fee.txt").write_text("0\n")
            update = dict(sessionUpdate="agent_message_chunk",content=dict(type="text",text="Adjusted the pickup fee."))
            print(json.dumps(dict(jsonrpc="2.0",method="session/update",params=dict(sessionId="checkout",update=update))),flush=True)
            result = dict(stopReason="end_turn")
        print(json.dumps(dict(jsonrpc="2.0",id=msg["id"],result=result)),flush=True)


def check():
    # The background NUS assistant tab visits this server, runs the checkout
    # and reports its rendered total. Never launch an installed browser.
    assert os.environ["PORT"] == os.environ["NUS_TEST_PORT"]
    profile = Path(os.environ["NUS_BROWSER_PROFILE"])
    assert profile.is_dir() and not any(profile.iterdir())
    project = Path(os.environ["NUS_ASSISTANT_FIXTURE"])
    with ThreadingHTTPServer(("127.0.0.1", int(os.environ["PORT"])), Local) as server:
        server.done = threading.Event()
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            (project.parent / "checkout-ready").touch()
            assert server.done.wait(12), "The assistant tab did not report a total"
            assert server.observed == "Total $32", server.observed
            print("NUS confirmed a $32 total in the assistant tab.")
        finally:
            server.shutdown()
            worker.join()


if __name__ == "__main__":
    {"acp":acp, "check":check}[sys.argv[1]]()
