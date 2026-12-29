"""Transport and durability contract, identical on both engines. Run only on disposable rooms."""
import concurrent.futures
from tempfile import TemporaryDirectory
import unittest
from urllib.parse import quote
from room_fixture import A, B, C, Host, request, seed

class Contract(unittest.TestCase):
    def setUp(self):
        tmp=TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.h=Host(tmp.name)
        self.addCleanup(self.h.stop)
        seed(self.h.media)
        self.h.start()
        self.get,self.cmd=self.h.get,self.h.command
        self.key=self.cmd("add",id=A)["current"]["key"]
        self.cmd("add",id=B)
        self.cmd("add",id=C)

    def test_transport(self):
        """Fault: accepting stale end/skip advances the adjacent song twice."""
        for old,new in [("left","right"),("right","left")]:
            rev=self.get("screen",{"screen":old,"claim":True})["seq"]
            self.get("screen",{"screen":new,"claim":True})
            self.assertFalse(self.get("screen",dict(screen=old,key=self.key,seq=rev,pos=140,ended=True))["master"])
            rev=self.get("screen",{"screen":new})["seq"]
            self.cmd("seek",key=self.key,value=25)
            s=self.get("screen",dict(screen=new,key=self.key,seq=rev,pos=140,ended=True))
            self.assertEqual((s["current"]["id"],s["pos"]),(A,25))
        self.cmd("skip",key=self.key)
        self.cmd("skip",409,key=self.key)
        s=self.get("state")
        self.assertEqual([s["current"]["id"],s["next"]["id"]],[B,C])

    def test_queue(self):
        """Fault: duplicate concurrent requests or broad reordering damages the neighbor."""
        with concurrent.futures.ThreadPoolExecutor(6) as pool:
            list(pool.map(lambda i:self.cmd("add",id=i),[C,B,A]*6))
        q=self.get("state")["queue"]
        self.assertEqual([x["id"] for x in q],[B,C])
        self.cmd("top",key=q[1]["key"])
        self.cmd("remove",key=q[0]["key"])
        self.cmd("favorite",id=B,value=True)
        self.cmd("pause",key=self.key,value=True)
        self.h.stop()
        self.h.start()
        s=self.get("state")
        self.assertEqual((s["current"]["id"],[i["id"] for i in s["queue"]],s["favorites"],s["paused"]),(A,[C],[B],True))
        self.cmd("pause",key=self.key,value=False)
        self.assertFalse(self.get("state")["paused"])

    def test_storage(self):
        """Fault: wrong-drive access or an obsolete end event after reattachment."""
        saved=(self.h.data/"room.json").read_bytes()
        rev=self.get("screen",dict(screen="tv",claim=True))["seq"]
        parked=self.h.root/"parked"
        self.h.media.rename(parked)
        self.h.media.mkdir()
        (self.h.media/".echo-library-id").write_text("0"*32)
        for path,payload in [("state",None),("command",dict(action="skip",key=self.key)),("rescan",{})]:
            self.assertEqual(self.get(path,payload,503)["code"],"storage_offline")
        self.assertEqual((self.h.data/"room.json").read_bytes(),saved)
        self.h.media.rename(self.h.root/"wrong")
        parked.rename(self.h.media)
        self.get("screen",dict(screen="tv",seq=rev,key=self.key,ended=True,pos=140))
        self.assertEqual(self.get("state")["current"]["id"],A)
        self.assertEqual(request(self.h.port,"/media/"+A+"/instrumental",status=206,headers={"Range":"bytes=0-4"},raw=True),b"local")

    def test_edits(self):
        """Fault: inverted drift, leaked correction or replaying an old calibration."""
        params=dict(id=A,key=self.key,base=0)
        self.cmd("pause",key=self.key,value=True)
        for sign in [1,-1]:
            old=self.get("lyrics/"+A)
            points=[dict(line=1,pos=20),dict(line=3,pos=80+1.2*sign)][::sign]
            self.cmd("fix",mode="drift",points=points,stamp=old["stamp"],**params)
            self.h.stop()
            self.h.start()
            self.assertEqual(self.get("lyrics/"+A)["lines"][2]["start"],50+.6*sign)
            self.assertEqual(self.get("lyrics/"+B)["lines"][2]["start"],50)
            self.cmd("fix",409,mode="drift",points=points,stamp=old["stamp"],**params)
            self.cmd("undo",**params)
            self.assertEqual(self.get("lyrics/"+A)["lines"],old["lines"])
        self.cmd("seek",key=self.key,value=20.6)
        self.cmd("fix",mode="line",line=1,stamp=old["stamp"],**params)
        self.assertEqual(self.get("lyrics/"+A)["lines"][1]["start"],20.6)
        self.cmd("undo",**params)

    def test_wishes(self):
        """Fault: recording a wish triggers preparation or collapses two languages."""
        for lang in ["国语","粤语","国语"]:
            self.cmd("wish",artist="歌手乙",title="你最珍贵",lang=lang)
        w=self.get("wishes")["items"]
        self.assertEqual([(x["lang"],[v["id"] for v in x["ready"]]) for x in w],[("粤语",[B]),("国语",[])])
        self.cmd("unwish",token=w[0]["token"])
        self.assertEqual(self.get("state")["wishCount"],1)
        self.assertEqual(self.get("state")["jobs"],[])

    def test_reports(self):
        """Fault: resolving one report clears an unrelated flag or quarantines the wrong song."""
        for i in (B,C,B): self.cmd("report",id=i,category="wrong",note="test")
        entries=self.get("reports")["items"]
        self.assertEqual(len(entries),2)
        t=next(x["token"] for x in entries if x["id"]==B)
        self.cmd("resolve",token=t,value=True)
        self.assertEqual(self.get("state")["flagged"],[C])
        self.cmd("resolve",token=t,value=False)
        self.assertEqual(self.get("state")["flagged"],[B,C])

    def test_selection(self):
        """Fault: selecting a language or pinyin returns the other version."""
        for query,ids in [("zxy nzzg",[A]), ("你最珍贵 粤语",[B]), ("英語",[C])]:
            self.assertEqual(self.get("search?q="+quote(query))["local"],ids)
        self.assertEqual(self.get("versions",dict(smart=True,artist="歌手乙",title="你最珍贵",lang="国语"))["ready"],[])
        self.assertEqual(len(self.get("library")["openSongs"]),16)

    def test_preparation(self):
        """Fault: a repeated preparation is persisted twice or is lost on restart."""
        item=dict(source="practice",id="EchoTrial01")
        for _ in range(2): self.get("prepare",item)
        self.h.stop()
        self.h.start()
        s=self.get("state")
        self.assertEqual([x["id"] for x in s["jobs"]],["EchoTrial01"])
        self.assertEqual(s["next"]["id"],B)

    def test_inputs(self):
        """Fault: a malformed control overwrites a valid playback value."""
        self.cmd("volume",value=.25)
        for v in [True,-.01,1.01]:
            self.cmd("volume",400,value=v)
        self.assertEqual(self.get("state")["volume"],.25)
        self.cmd("original",400,key=self.key,value=True)
        self.assertFalse(self.get("state")["original"])

if __name__=="__main__":unittest.main(verbosity=2)
