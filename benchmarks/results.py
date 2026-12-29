"""Print the interval across trials, without combining operations into extra independent trials."""
import json
from pathlib import Path
import sys
from statistics import median

def read(path):
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]

def span(values):
    return f'{min(values):.2f}–{max(values):.2f}'

def values(rows,field):
    out=[]
    for item in rows:
        for k in field.split('.'):item=item[k]
        out.append(item)
    return out

def report(folder):
    rows=read(folder/'backend.jsonl')
    displays=read(folder/'display.jsonl')
    def compare(label,a,b,key):
        x=values(a,key)
        y=values(b,key)
        if len(x)!=len(y) or len(x)<2:raise ValueError('Missing paired rounds')
        decision='no measurable difference' if max(min(x),min(y))<=min(max(x),max(y)) else f'{100*(1-median(y)/median(x)):+.1f}%'
        print(f'{label:32s} {len(x):2d} {span(x):>19} {span(y):>19}   {decision}')
    print(f'{"Measurement":32s}  n {"Python":>19} {"Rust":>19}   Reduction in median')
    py,rs=([r for r in rows if r['engine']==engine] for engine in ['Python','Rust'])
    for key in ['empty_start_ms','empty_rss_mib','library_start_ms','loaded_rss_mib','first_search_ms','warm_rss_mib','search_ms.median','search_ms.p95','library_ms.median']:
        compare(key,py,rs,key)
    for rate in sorted(set(x['rate'] for x in py[0]['load'])):
        a,b=([v for r in g for v in r['load'] if v['rate']==rate] for g in [py,rs])
        for key in ['state_ms.median','state_ms.p95','state_ms.p99','command_ms.median','command_ms.p95','cpu_s','rss_mib']:
            compare(str(rate)+' rps '+key,a,b,key)
    if (folder/'bursts.jsonl').exists():
        trials=read(folder/'bursts.jsonl')
        a,b=([r for r in trials if r['engine']==engine] for engine in ['Python','Rust'])
        compare("64 readers, full batch (ms)",a,b,"batch_ms.median")
    if (folder/'practice.jsonl').exists():
        trials=read(folder/'practice.jsonl')
        a,b=([r for r in trials if r['engine']==engine] for engine in ['Python','Rust'])
        compare("practice to partial MP4 (s)",a,b,"ready_s")
    for mode in ['poll','push']:
        a,b=([r for r in displays if r['variant']==e+'/'+mode] for e in ['Python','Rust'])
        for key in ['ms.median','ms.p95']:compare('video '+mode+' '+key,a,b,key)
    print(f'{"Playback":32s}  n {"Polling":>19} {"Push":>19}   Reduction in median')
    for engine in ['Python','Rust']:
        a,b=([r for r in displays if r['variant']==engine+'/'+mode] for mode in ['poll','push'])
        for key in ['ms.median','ms.p95']:compare(engine+' '+key,a,b,key)

if __name__=='__main__':report(Path(sys.argv[1]))
