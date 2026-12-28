"""Measure language-server memory over LSP (Linux only).

Usage: python3 tools/lsp_memory.py <django-checkout> <label> <server command...>
Opens django/db/models/query.py, requests one hover, samples memory (PSS, whole
process tree) for 40 s. Install the server yourself; use an absolute path to it.
"""
import subprocess,json,sys,time,os,threading
root,name,cmd=sys.argv[1],sys.argv[2],sys.argv[3:]
f=root+'/django/db/models/query.py'
p=subprocess.Popen(cmd,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,cwd=root)
t=time.time(); lock=threading.Lock(); hover=[None]
def send(m):
    b=json.dumps({"jsonrpc":"2.0",**m}).encode()
    with lock: p.stdin.write(b"Content-Length: %d\r\n\r\n"%len(b)+b); p.stdin.flush()
init=threading.Event()
def rd():
    while 1:
        n=0
        while 1:
            l=p.stdout.readline()
            if not l: return
            if l==b"\r\n": break
            if l.lower().startswith(b"content-length"): n=int(l.split(b":")[1])
        m=json.loads(p.stdout.read(n))
        if m.get("id")==1 and "method" not in m: init.set()
        elif m.get("id")==2 and "method" not in m: hover[0]=(time.time()-t, 'error' if 'error' in m else ('ok' if m.get('result') else 'null'))
        elif "method" in m and "id" in m:
            r=[{} for _ in m["params"]["items"]] if m["method"]=="workspace/configuration" else None
            send({"id":m["id"],"result":r})
threading.Thread(target=rd,daemon=True).start()
u="file://"+root
send({"id":1,"method":"initialize","params":{"processId":os.getpid(),"rootUri":u,"workspaceFolders":[{"uri":u,"name":"x"}],"capabilities":{"workspace":{"configuration":True,"workspaceFolders":True},"textDocument":{"hover":{},"publishDiagnostics":{}}}}})
init.wait(20); send({"method":"initialized","params":{}})
s=open(f).read(); fu="file://"+f
ln=next(i for i,x in enumerate(s.split("\n")) if x.startswith("class QuerySet"))
send({"method":"textDocument/didOpen","params":{"textDocument":{"uri":fu,"languageId":"python","version":1,"text":s}}})
send({"id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":fu},"position":{"line":ln,"character":8}}})
def mem():
    tot=pk=0
    ids=[p.pid]
    for q in ids:
        try:
            ids+=[int(x) for x in open(f"/proc/{q}/task/{q}/children").read().split()]
            for l in open(f"/proc/{q}/smaps_rollup"):
                if l.startswith("Pss:"): tot+=int(l.split()[1])
        except OSError: pass
    return tot//1024
peak=0
while time.time()-t<40: peak=max(peak,mem()); time.sleep(.3)
print(f"{name}: final_PSS={mem()}MB sampled_peak={peak}MB hover={hover[0]}"); p.kill()
