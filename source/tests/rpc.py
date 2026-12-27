"""Проверка фактического ELF через QEMU на локальном ПК. BLE отсутствует, успех не подставляется."""
import fcntl, json, os, struct, selectors, subprocess, sys, tempfile, time
from pathlib import Path
assert sys.platform.startswith("linux") and not Path("/tmp/bt-daemon-socket").exists()
exe = Path(sys.argv[1]).resolve()
qemu = Path(sys.argv[2]).resolve()
assert qemu.name=="qemu-aarch64"
manifest = json.loads((Path(__file__).resolve().parents[1]/"plugin.json").read_text())
counter=0
def send(obj):
    b=json.dumps(obj,ensure_ascii=False).encode()
    child.stdin.write(struct.pack("<I",len(b))+b)
    child.stdin.flush()
def read(n,deadline):
    buf=b""
    while len(buf)<n:
        assert sel.select(max(0,deadline-time.monotonic())), "RPC timeout"
        part=os.read(child.stdout.fileno(),n-len(buf))
        assert part,"EOF from plugin"
        buf+=part
    return buf
def receive(timeout=3):
    end=time.monotonic()+timeout
    n,=struct.unpack("<I",read(4,end))
    assert 0<n<=4194304,n
    return json.loads(read(n,end))
def request(method,params=None):
    global counter
    counter+=1
    send({"id":counter,"method":method,"params":params})
    return counter
def call(method,params=None,limit=2,error=False):
    i=request(method,params)
    reply=receive(limit)
    assert reply["id"]==i and "method" not in reply,reply
    assert ("error" in reply)==error,reply
    return reply.get("result")
def tool(name,a=None,error=False):
    return call("tool",{"name":"lotuslamp_"+name,"arguments":a or {}},limit=14,error=error)
def panel(action,step="",value=""):
    return call("panel.action",dict(action=action,step=step,value=value),limit=20)
def launch(settings):
    global child,sel
    child=subprocess.Popen([str(qemu),str(exe)],cwd=data,env={},stdin=subprocess.PIPE,stdout=subprocess.PIPE,bufsize=0)
    sel=selectors.DefaultSelector()
    sel.register(child.stdout,selectors.EVENT_READ)
    r=call("init",{"id":"lotuslamp-g","api":2,"settings":settings,"info":{}},5)
    assert r["api"]==2
    names=["list_devices","get_state","set_power","set_color","set_brightness","discover","group_control"]
    assert sorted(t["name"] for t in r["tools"])==sorted("lotuslamp_"+n for n in names)
    assert all(t["type"]=="function" and "function" not in t and t["parameters"]["type"]=="object" for t in r["tools"])
def close():
    assert call("shutdown",limit=1) is None
    child.stdin.close()
    assert child.wait(3)==0
    sel.close()
    child.stdout.close()
with tempfile.TemporaryDirectory(prefix="lamp-rpc-") as tmp:
    data=Path(tmp)/"data"; data.mkdir()
    try:
        launch({})
        # Независимый дескриптор не может получить блокировку активного экземпляра.
        with (data/"ble.lock").open("rb") as other:
            try: fcntl.flock(other, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError: pass
            else: raise AssertionError("BLE lock is missing")
        lamps=tool("list_devices")["devices"]
        assert [d["id"] for d in lamps]==["melk_oc21_53","melk_oc21_09"]
        assert all(d["observed"] is None and d["source_of_state"]=="unknown" for d in tool("get_state")["devices"])
        assert call("command","включи музыку") is None
        assert call("voice.command",{"text":"скажи время"})["status"]=="declined"
        assert panel("color")["prompt"]["type"]=="select"
        opts=panel("brightness")["prompt"]["options"]
        assert [x["label"] for x in opts]==["Гирлянда","Торшер","Все светильники"]
        assert panel("brightness","target",opts[0]["value"])["prompt"]["type"]=="text"
        # Настоящий вызов без контроллера. Проверяем порядок и отсутствие ложной озвучки.
        r=call("command","включи торшер")
        assert r=={"handled":True,"answer":""}
        cb=receive()
        assert cb["method"]=="dialog.active"
        send({"id":cb["id"],"result":False})
        cb=receive()
        assert cb["method"]=="say" and "Нет сокета" in cb["params"]["text"],cb
        send({"id":cb["id"],"result":None})
        state=tool("get_state")["devices"]
        assert state[0]["availability"]=="unknown" and state[1]["availability"]=="unavailable" and state[1]["last_sent"] is None
        tool("set_brightness",{"device":"торшер","brightness":0},error=True)
        tool("group_control",{"devices":["all"],"power":False,"color":"белый"},error=True)
        tool("set_color",{"device":"гирлянда","color":"#Z00000"},error=True)
        assert tool("discover")["status"]=="failed"
        assert "Нет сокета" in panel("scan")["message"]
        conf={"lamps":manifest["settings"][0]["default"],"speak":False}
        conf["lamps"].append({"name":"Лента","mac":"CA:34:12:34:56:78","aliases":"подсветка","profile":"53"})
        call("configure",conf)
        assert len(tool("list_devices")["devices"])==3
        assert call("voice.command",{"text":"лотус ламп включи подсветку"})["status"]=="handled"
        ids={request("tool",{"name":"lotuslamp_group_control","arguments":{"devices":["all"],"power":True}}) for _ in range(4)}
        tickets=[]
        for _ in range(4):
            reply=receive()
            ids.remove(reply["id"])
            x=reply["result"]; tickets.append(x["ticket"])
            assert x["status"]=="failed" and len(x["results"])==3 and all(not item["writes"] for item in x["results"])
        assert not ids and sorted(tickets)==list(range(min(tickets),min(tickets)+4))
        for n in tickets:
            assert tool("get_state",{"ticket":n})["status"]=="failed"
        assert tool("get_state")["pending"]==0
        conf["lamps"].pop()
        call("configure",conf)
        assert len(tool("list_devices")["devices"])==2
        close()
        saved=json.loads((data/"lotus-data.json").read_text())
        assert len(saved["states"])==2
        launch({})
        assert all(d["observed"] is None and d["last_sent"] is None and d["availability"]=="unknown" and d["last_error"] for d in tool("get_state")["devices"])
        close()
        print("PASS  ARM64 API 2: init, 7 tools, panel, voice, callback, exclusive BLE lock, concurrent failures, configure, persistence, shutdown")
    finally:
        if 'child' in globals() and child.poll() is None:
            child.kill()
            child.wait()
