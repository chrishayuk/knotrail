"""A model on this machine, through Ollama's HTTP API."""
import json
import urllib.error
import urllib.request

ROOT = "http://localhost:11434/api/"
OPTIONS = {"temperature": 0, "seed": 1, "num_ctx": 32768, "num_predict": 8192}
KEEP = "10m"
TOOLS, THINKING = "tools", "thinking"


def _post(path, body, seconds):
    data = json.dumps(body).encode()
    request = urllib.request.Request(
        ROOT + path, data, {"Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(request, timeout=seconds) as answer:
            return json.load(answer)
    except urllib.error.HTTPError as error:
        reason = error.read().decode(errors="replace")
        raise RuntimeError(f"{error.code}: {reason}") from error


def capabilities(model):
    return _post("show", {"model": model}, 30).get("capabilities", [])


def chat(model, messages, tools, think, seconds):
    body = {"model": model, "messages": messages, "stream": False,
            "options": OPTIONS, "keep_alive": KEEP}
    if tools:
        body["tools"] = tools
    if think:
        body["think"] = think
    return _post("chat", body, seconds)


def unload(model):
    _post("generate", {"model": model, "keep_alive": 0}, 30)


def as_functions(tools):
    """Tools of an MCP server in the form that Ollama takes."""
    return [{"type": "function", "function": {
        "name": tool["name"],
        "description": tool["description"],
        "parameters": tool["inputSchema"],
    }} for tool in tools]
