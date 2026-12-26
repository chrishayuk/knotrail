"""The MCP server as a child process that reads and writes lines."""
import json
import queue
import subprocess
import threading

VERSION = "2025-11-25"
SECONDS = 30


class Server:
    def __init__(self, program, directory):
        self.process = subprocess.Popen(
            [program, directory], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.lines = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()
        self.count = 0
        opened = self.ask("initialize", {
            "protocolVersion": VERSION,
            "capabilities": {},
            "clientInfo": {"name": "qualify", "version": "0"},
        })
        self.instructions = opened["instructions"]
        self._send({"method": "notifications/initialized"})
        self.tools = self.ask("tools/list", {})["tools"]

    def _read(self):
        for line in self.process.stdout:
            self.lines.put(line)
        self.lines.put(None)

    def _send(self, message):
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", **message}) + "\n")
        self.process.stdin.flush()

    def ask(self, method, params):
        self.count += 1
        self._send({"id": self.count, "method": method, "params": params})
        answer = None
        # An answer that came too late belongs to an earlier question.
        while answer is None or answer.get("id") != self.count:
            try:
                line = self.lines.get(timeout=SECONDS)
            except queue.Empty:
                raise RuntimeError(f"no answer in {SECONDS} seconds") from None
            if line is None:
                raise RuntimeError("the server has ended")
            try:
                answer = json.loads(line)
            except ValueError:
                raise RuntimeError("the server wrote something that is not JSON") from None
        if "error" in answer:
            raise ValueError(answer["error"]["message"])
        return answer["result"]

    def call(self, tool, arguments):
        """What a tool says, and whether it did what it was asked."""
        try:
            result = self.ask("tools/call", {"name": tool, "arguments": arguments})
        except ValueError as reason:
            return str(reason), False
        return result["content"][0]["text"], not result["isError"]

    def close(self):
        self.process.stdin.close()
        try:
            self.process.wait(SECONDS)
        except subprocess.TimeoutExpired:
            self.process.kill()
