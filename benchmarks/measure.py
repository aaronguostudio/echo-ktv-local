"""Controlled comparison on loopback. Run the Python reference and release binary sequentially."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from http.client import HTTPConnection
import json
from math import ceil
from pathlib import Path
import statistics
from subprocess import check_output
from tempfile import TemporaryDirectory
from time import perf_counter as clock,sleep
from urllib.parse import quote
from room_fixture import Host, seed, NATIVE, A, B, C, started

def summary(samples):
    v=sorted(samples)
    return dict(n=len(v),min=round(v[0],3),median=round(statistics.median(v),3),
                p95=round(v[ceil(.95*len(v))-1],3),p99=round(v[ceil(.99*len(v))-1],3),max=round(v[-1],3))

def process(pid):
    cpu,rss=check_output(["ps","-p",str(pid),"-o","time=,rss="],text=True).split()
    seconds=0.
    for part in cpu.split(":"):
        seconds=seconds*60+float(part)
    return seconds,round(int(rss)/1024,2)

def call(c,path="state",body=None):
    t=clock()
    data=json.dumps(body) if body else None
    c.request("POST" if body else "GET","/api/"+path,data,{"Content-Type":"application/json"})
    r=c.getresponse()
    content=r.read()
    end=clock()
    if r.status!=200:raise RuntimeError((r.status,content[:120]))
    return (end-t)*1000,json.loads(content)

def until(t):
    delta=t-clock()
    if delta>0:sleep(delta)

def steady(h,rate,key):
    duration=5
    n=rate*duration
    lanes=min(8,rate)
    start=clock()+.12
    def reader(lane):
        c=HTTPConnection('127.0.0.1',h.port,timeout=4)
        times=[]
        delay=[]
        try:
            for i in range(lane,n,lanes):
                due=start+i/rate
                until(due)
                delay.append((clock()-due)*1000)
                elapsed,d=call(c)
                if d["current"]["id"]!=A or d["next"]["id"]!=B or len(d["queue"])!=2:
                    raise AssertionError("wrong current song, neighbor or queue")
                times.append(elapsed)
        finally:c.close()
        return times,delay
    ctl=HTTPConnection("127.0.0.1",h.port,timeout=4)
    commands=[]
    with ThreadPoolExecutor(lanes) as pool:
        pending=[pool.submit(reader,i) for i in range(lanes)]
        until(start-.025)
        cpu0,_=process(h.p.pid)
        for i in range(40):
            until(start+(i+.5)*duration/40)
            elapsed,d=call(ctl,"command",dict(action="pause",key=key,value=i%2==0))
            if d["paused"]!=(i%2==0) or d["current"]["id"]!=A:
                raise AssertionError("pause was ignored or changed the recording")
            commands.append(elapsed)
        ctl.close()
        results=[f.result() for f in pending]
        until(start+duration)
        elapsed=clock()-start
        cpu,rss=process(h.p.pid)
    times=[x for s,_ in results for x in s]
    if len(times)!=n or elapsed>duration*1.1: raise RuntimeError("missed traffic target")
    return dict(rate=rate,seconds=round(elapsed,3),state_ms=summary(times),command_ms=summary(commands),
                send_lag_ms=summary([x for _,s in results for x in s]),cpu_s=round(cpu-cpu0,3),rss_mib=rss)

def run(program,iteration,count,rates):
    with TemporaryDirectory(prefix="echo-perf-") as tmp:
        host=Host(tmp,program)
        row={}
        with started(host) as ms:
            row.update(empty_start_ms=round(ms,3),empty_rss_mib=process(host.p.pid)[1])
        seed(host.media,count)
        with started(host) as ms:
            row.update(tracks=count,library_start_ms=round(ms,3),loaded_rss_mib=process(host.p.pid)[1])
            for song in (A,B,C):s=host.command("add",id=song)
            key=s["current"]["key"]
            c=HTTPConnection("127.0.0.1",host.port,timeout=12)
            # Every query has an independent target, including an unmatchable name.
            queries=[("zxy nzzg",[A]),("你最珍贵 粤语",[B]),("Sample Starry Night",[C]),("zzxxnonexistent",[])]
            timings=[]
            for batch in range(7):
                for query,ids in queries:
                    elapsed,result=call(c,"search?q="+quote(query))
                    if result["local"]!=ids:raise AssertionError((query,result["local"][:6]))
                    if batch:timings.append(elapsed)
                    elif query==queries[0][0]:row["first_search_ms"]=round(elapsed,3)
            row["search_ms"]=summary(timings)
            downloads=[]
            for i in range(9):
                elapsed,result=call(c,"library")
                if len(result["items"])!=count:raise AssertionError("library omitted recordings")
                if i:downloads.append(elapsed)
            row["library_ms"]=summary(downloads)
            c.close()
            row["warm_rss_mib"]=process(host.p.pid)[1]
            row["load"]=[steady(host,r,key) for r in rates]
        return row

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("python_root",type=Path)
    p.add_argument("--rounds",type=int,default=3)
    p.add_argument("--tracks",type=int,default=1000)
    p.add_argument("--rates",type=int,nargs="+",default=[4,80,800])
    args=p.parse_args()
    variants=[("Python",args.python_root/"home.py"),("Rust",NATIVE)]
    for i in range(args.rounds):
        rates=args.rates[i%len(args.rates):]+args.rates[:i%len(args.rates)]
        for name,path in variants[::1 if i%2==0 else -1]:
            result=run(path,i,args.tracks,rates)
            print(json.dumps(dict(round=i+1,engine=name,**result)),flush=True)
