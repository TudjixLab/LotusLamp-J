"""Local build gate. No device I/O; no archive is emitted on a failed check."""
import hashlib,io,json,re,os,struct,sys,tomllib,zipfile,xml.etree.ElementTree as ET
from pathlib import Path
if not __debug__:
    sys.exit("Run the packager without -O")
root=Path(__file__).resolve().parents[1]
os.chdir(root)
limit=2621440
def sha(data):
    return hashlib.sha256(data).hexdigest()
def valid_id(s):
    return re.fullmatch(r"[a-z0-9][a-z0-9-]{1,31}",s)
def settings(fields,depth=0):
    assert depth<=3 and len({f["key"] for f in fields})==len(fields)
    for f in fields:
        assert re.fullmatch(r"[a-zA-Z0-9_.-]{1,64}",f["key"])
        assert f["type"] in ("text","select","bool","range","repeater")
        if f["type"]=="range":
            assert f["min"]<=f["default"]<=f["max"] and f["step"]>0
        if f["type"]=="select":
            assert f["default"] in f["options"]
        if f["type"]=="repeater":
            assert f["fields"] and 1<=f["max_items"]<=200
            assert len(f["default"])<=f["max_items"]
            assert all(set(r)=={x["key"] for x in f["fields"]} for r in f["default"])
            settings(f["fields"],depth+1)
def elf(data,bits,arch):
    assert data[:7]==b"\x7fELF"+bytes([bits//32,1,1])
    typ,machine=struct.unpack_from("<HH",data,16)
    assert typ in (2,3) and machine==arch
    if bits==64:
        pos,=struct.unpack_from("<Q",data,32)
        size,n=struct.unpack_from("<HH",data,54)
        assert not {2,3}.intersection(struct.unpack_from("<I",data,pos+i*size)[0] for i in range(n))
    else:
        assert b"/lib/ld-linux-armhf.so.3\0" in data and b"libbsa.so\0" in data
        assert struct.unpack_from("<I",data,36)[0]&0x400
        versions=set(re.findall(rb"GLIBC_([0-9.]+)\x00",data))
        assert versions and all(tuple(map(int,x.split(b".")))<=(2,23) for x in versions)
def manifest():
    b=Path("plugin.json").read_bytes()
    m=json.loads(b)
    assert len(b)<=262144 and valid_id(m["id"]) and m["id"]==m["main"]=="lotuslamp-g"
    assert (m["name"],m["author"],m["version"])==("LotusLamp G","Tudjix Lab","1.0.0")
    assert (m["kind"],m["category"],m["arch"],m["api"],m["min_core"])==("rust","home","arm64",2,"0.11.7")
    assert set(m["permissions"])=={"dialog","say"} and set(m["provides"])=={"tools","commands"}
    a=m["actions"]
    assert len({x["id"] for x in a})==len(a)<=16 and all(valid_id(x["id"]) and 0<len(x["label"])<=120 for x in a)
    settings(m["settings"])
    svg=Path("icon.svg").read_bytes()
    assert m["icon"]=="icon.svg" and len(svg)<=16384
    tree=ET.fromstring(svg)
    assert tree.attrib["viewBox"]=="0 0 24 24"
    assert all(t.tag.split("}")[-1] in ("svg","path") for t in tree.iter())
    assert not re.search(rb"on\w+\s*=|javascript:|<!|href|url\(",svg,re.I)
    return b,svg
def package(binary):
    b,icon=manifest()
    app=Path(binary).read_bytes()
    writer=Path("assets/extra-client").read_bytes()
    scanner=Path("assets/discovery").read_bytes()
    assert sha(writer)=="6c91126b81203ed42548732436b29a719360b6ef00fe4bf8e89ac35d9eff8472"
    assert sha(scanner)=="59003adcf6716d0a92282baf1117d861a19b6646cc7d5a703cbc547d9ab85e6e"
    elf(app,64,183)
    for f in (writer,scanner):
        elf(f,32,40)
    assert b"WAITING FOR BLE DELIVERY: 3 seconds" in writer
    assert b"GATT WRITE COMPLETE:" in writer and b"MELK-OC21" in scanner
    lock=tomllib.loads(Path("Cargo.lock").read_text())
    sdk=next(p for p in lock["package"] if p["name"]=="jarvis-plugin-sdk")
    assert sdk["version"]=="0.1.0" and sdk["source"].endswith("#3afeeed0eaf8e0d36cbf8d46964133c4bae3f087")
    notices=Path("LICENSE").read_bytes()+b"\n"+Path("assets/THIRD_PARTY.txt").read_bytes()
    entries={"plugin.json":b,"lotuslamp-g":app,"icon.svg":icon,"ble-client":writer,"ble-scan":scanner,"LICENSES.txt":notices}
    stream=io.BytesIO()
    with zipfile.ZipFile(stream,"w") as z:
        for name,data in entries.items():
            f=zipfile.ZipInfo(name,(2026,1,1,0,0,0))
            f.create_system=3
            f.external_attr=(0o100700 if name=="lotuslamp-g" else 0o100644)<<16
            z.writestr(f,data,zipfile.ZIP_DEFLATED,compresslevel=9)
    raw=stream.getvalue()
    with zipfile.ZipFile(io.BytesIO(raw)) as z:
        assert z.testzip() is None and z.namelist()==list(entries)
        assert all(z.read(k)==v for k,v in entries.items())
        expanded=sum(e.file_size for e in z.infolist())
        assert expanded==sum(map(len,entries.values()))
    if max(len(raw),expanded)>limit:sys.exit(f"Size limit exceeded: zip {len(raw)}, expanded {expanded}")
    report=dict(zip_bytes=len(raw),expanded_bytes=expanded,sha256=sha(raw),entries={k:len(v) for k,v in entries.items()})
    print(json.dumps(report,indent=2))
    if "--check" not in sys.argv:
        dist=Path("dist")
        dist.mkdir(exist_ok=True)
        tmp=dist/"package.tmp"
        tmp.write_bytes(raw)
        tmp.replace(dist/"jarvis-plugin-arm64.zip")
if __name__=="__main__":
    package(sys.argv[1])
