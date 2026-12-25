"""Drive headless Chromium (with software WebGPU) over --remote-debugging-pipe:
open a URL, print its console (workers' too) for SECONDS, then save a screenshot. Run
web/serve.py first. Reusing PROFILE keeps the
browser's storage (saves, player id) between runs, for the same origin
(host and port).
SIZE=W,H is how big the window is; with UNTIL=TEXT it's over, with no picture,
once the console has said that.
Usage: web/shot.py URL PROFILE SECONDS OUT.png [JS-to-eval-at-end]"""
import base64, json, os, subprocess, sys, time, select

url, profile, secs, out = sys.argv[1], sys.argv[2], float(sys.argv[3]), sys.argv[4]
js = sys.argv[5] if len(sys.argv) > 5 else None
r_in, w_in = os.pipe()    # we write, chrome reads (fd 3)
r_out, w_out = os.pipe()  # chrome writes (fd 4), we read
def fds():
    os.dup2(r_in, 3); os.dup2(w_out, 4)
flags = ["--headless=new", "--no-sandbox", "--enable-unsafe-webgpu", "--enable-unsafe-swiftshader",
         "--use-angle=swiftshader", "--use-gl=angle", "--enable-features=Vulkan",
         "--use-webgpu-adapter=swiftshader", "--remote-debugging-pipe", "--mute-audio",
         "--autoplay-policy=no-user-gesture-required", f"--window-size={os.environ.get('SIZE', '800,600')}",
         f"--user-data-dir={profile}", "about:blank"]
p = subprocess.Popen(["chromium", *flags], preexec_fn=fds, pass_fds=(3, 4),
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
os.close(r_in); os.close(w_out)
until = os.environ.get("UNTIL"); said = False
buf = b""; nid = 0; replies = {}
def send(method, params=None, session=None):
    global nid
    nid += 1
    msg = {"id": nid, "method": method, "params": params or {}}
    if session: msg["sessionId"] = session
    os.write(w_in, json.dumps(msg).encode() + b"\0")
    return nid
def pump(timeout):
    global buf, said
    end = time.time() + timeout
    while time.time() < end and not said:
        rl, _, _ = select.select([r_out], [], [], max(0, end - time.time()))
        if not rl: break
        chunk = os.read(r_out, 1 << 20)
        if not chunk: break
        buf += chunk
        while b"\0" in buf:
            raw, buf = buf.split(b"\0", 1)
            m = json.loads(raw)
            if "id" in m: replies[m["id"]] = m
            elif m.get("method") == "Target.attachedToTarget":
                # A worker: hear its console too.
                send("Runtime.enable", session=m["params"]["sessionId"])
                send("Runtime.runIfWaitingForDebugger", session=m["params"]["sessionId"])
            elif m.get("method") == "Runtime.consoleAPICalled":
                args = m["params"]["args"]
                line = " ".join(str(a.get("value", a.get("description", ""))) for a in args)
                print("CONSOLE", line, flush=True)
                said = said or bool(until and until in line)
            elif m.get("method") == "Log.entryAdded":
                e = m["params"]["entry"]
                print("LOG", e.get("level"), e.get("text"), flush=True)
            elif m.get("method") == "Runtime.exceptionThrown":
                print("EXCEPTION", m["params"]["exceptionDetails"].get("text"), flush=True)
def call(method, params=None, session=None, timeout=30):
    i = send(method, params, session)
    end = time.time() + timeout
    while i not in replies and time.time() < end:
        pump(0.2)
    return replies.pop(i, {}).get("result", {})
tid = call("Target.createTarget", {"url": "about:blank"})["targetId"]
sid = call("Target.attachToTarget", {"targetId": tid, "flatten": True})["sessionId"]
call("Runtime.enable", session=sid)
call("Log.enable", session=sid)
call("Target.setAutoAttach", {"autoAttach": True, "waitForDebuggerOnStart": False, "flatten": True}, session=sid)
call("Page.enable", session=sid)
call("Page.navigate", {"url": url}, session=sid)
pump(secs)
if said:
    p.kill()
    sys.exit()
if js:
    res = call("Runtime.evaluate", {"expression": js, "awaitPromise": True,
                                    "returnByValue": True, "userGesture": True}, session=sid)
    print("EVAL", json.dumps(res.get("result", {}).get("value")))
shot = call("Page.captureScreenshot", {"format": "png"}, session=sid, timeout=60)
if "data" in shot:
    open(out, "wb").write(base64.b64decode(shot["data"]))
    print("SHOT", out)
try:
    call("Browser.close", timeout=5)
except Exception:
    pass
p.wait(timeout=10)
