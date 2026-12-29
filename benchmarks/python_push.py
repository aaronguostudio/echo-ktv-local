"""Benchmark-only companion for the unchanged Python room. Only binds to loopback."""
import argparse
import os
from pathlib import Path
import sys
import threading
from websockets.sync.server import serve as sockets
from waitress import serve
from flask import request,Response

parser=argparse.ArgumentParser()
parser.add_argument("baseline",type=Path)
parser.add_argument("--port",type=int,required=True)
parser.add_argument("--data",type=Path,required=True)
parser.add_argument("--media",type=Path,required=True)
args=parser.parse_args()
sys.path.insert(0,str(args.baseline.resolve()))
os.environ.update(ECHO_CORE="1",ECHO_YOUTUBE="0",ECHO_BILIBILI="0",ECHO_LIBRARY="0")
import home

app=home.build(args.data,args.media,"127.0.0.1",args.port,False)
clients=set()
guard=threading.Lock()
def display(ws):
    with guard:clients.add(ws)
    try:
        for _ in ws:pass
    finally:
        with guard:clients.discard(ws)

with sockets(display,"127.0.0.1",0,origins=["http://127.0.0.1:"+str(args.port)],compression=None) as server:
    threading.Thread(target=server.serve_forever,daemon=True).start()
    endpoint="ws://127.0.0.1:"+str(server.socket.getsockname()[1])
    extension=(Path(__file__).resolve().parent.parent/"clients/web/events.js").read_text().replace("location.host",repr(endpoint[5:]))
    def attach(resp):
        if request.path in ("/tv","/tv/"):
            resp.headers["Content-Security-Policy"]+="; connect-src 'self' "+endpoint
        if request.path=="/api/capabilities" and resp.status_code==200:
            data=resp.get_json()
            data["capabilities"]["websocket"]=True
            resp.set_data(app.json.dumps(data))
        if request.path=="/static/events.js":
            return Response(extension,mimetype="application/javascript")
        if request.path=="/api/command" and resp.status_code==200:
            with guard:targets=list(clients)
            for c in targets:
                try:c.send("changed")
                except OSError:pass
        return resp
    app.after_request_funcs.setdefault(None,[]).insert(0,attach)
    serve(app,listen="127.0.0.1:"+str(args.port),threads=12,channel_timeout=40,
          outbuf_high_watermark=512*1024,max_request_body_size=12000,clear_untrusted_proxy_headers=True)
