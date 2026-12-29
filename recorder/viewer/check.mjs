// Compare the exact decoder in the single-file player with FFmpeg.
// Requires Node 24+, ffprobe, ffmpeg. Reads only a provided UL Record clip.
import {openAsBlob, readFileSync, writeFileSync} from "node:fs"
import {execFileSync} from "node:child_process"
import {createHash} from "node:crypto"
import {runInThisContext} from "node:vm"
import assert from "node:assert/strict"
const [player, sample, selection="all", mode="normal"]=process.argv.slice(2)
const html=readFileSync(player,"utf8")
const source=html.match(/<script id="ul-core">([\s\S]+?)<\/script>/)?.[1]
assert(source,"Missing player core")
const Clip=runInThisContext(source+"; ULClip")
const blob=await openAsBlob(sample)
await assert.rejects(Clip.open(new Blob([new Uint8Array(90)])))
await assert.rejects(Clip.open(blob.slice(0,42)))
await assert.rejects(Clip.open(blob.slice(0,-1)))
const clip=await Clip.open(blob)
const run=(cmd,args)=>execFileSync(cmd,["-v","error",...args],{encoding:"utf8",maxBuffer:1024*1024*48})
const meta=JSON.parse(run("ffprobe",["-show_entries","stream=codec_name,width,height:packet=pts_time,size,flags:format=duration","-of","json",sample]))
const {width,height,codec_name}=meta.streams[0]
assert.equal(codec_name,"zmbv")
assert.equal(clip.width,width)
assert.equal(clip.height,height)
assert.equal(clip.packets.length,meta.packets.length)
assert.equal(clip.duration,Math.max(clip.packets.at(-1).time+1,Math.round(10000*meta.format.duration)))
for(const [i,p] of clip.packets.entries()){
  const f=meta.packets[i]
  assert.equal(p.time,Math.round(Number(f.pts_time)*10000))
  assert.equal(p.key,f.flags.includes("K"))
  assert.equal(p.len,Number(f.size))
  assert.equal(clip.indexAt(p.time),i)
  if(i>0)assert.equal(clip.indexAt(p.time-1),i-1)
}
assert.equal(clip.indexAt(NaN),0)
assert.equal(clip.indexAt(clip.duration),clip.packets.length-1)
let picks=selection==="all"?clip.packets.map((_,i)=>i):selection.split(",").map(Number)
picks=picks.map(i=>i<0?clip.packets.length+i:i)
const wanted=new Set(picks)
const todo=Array.from(wanted).sort((a,b)=>a-b)
const filters=selection==="all"?[]:["-vf","select="+todo.map(i=>"eq(n\\,"+i+")").join("+")]
const ff=run("ffmpeg",["-threads","1","-nostdin","-xerror","-i",sample,...filters,"-fps_mode","passthrough","-threads","1","-pix_fmt","rgba","-f","framehash","-hash","sha256","-"])
const hashes=ff.split("\n").filter(l=>l && !l.startsWith("#")).map(l=>l.split(",").pop().trim())
assert.equal(hashes.length,todo.length)
const reference=new Map(todo.map((i,n)=>[i,hashes[n]]))
const hash=x=>createHash("sha256").update(x).digest("hex")
let n=0
for(const index of picks) {
  const result=await clip.frame(index)
  assert(result)
  assert.equal(clip.current,index)
  const got=hash(clip.rgba)
  assert.equal(got,reference.get(index),"mismatched RGBA in frame "+index+" got "+got+" vs "+reference.get(index))
  n++
}
// Optionally preserve the ordered, matched FFmpeg and viewer hashes.
if (process.env.ULPLAY_HASH_RECORD) {
  const records=["frame,pts_tick,rgba_sha256",...todo.map(i=>[i,clip.packets[i].time,reference.get(i)].join(","))]
  writeFileSync(process.env.ULPLAY_HASH_RECORD,records.join("\n")+"\n",{flag:"wx"})
}
const before=clip.current
assert.equal(await clip.frame(0,()=>false),null)
assert.equal(clip.current,before)
await assert.rejects(clip.frame(-1))
await assert.rejects(clip.frame(clip.packets.length))
if(mode==="negative"){
  const data=new Uint8Array(await blob.arrayBuffer())
  // The container duration is floating point. A prompt stop can leave
  // less than half a tick between the last packet and the end of the clip.
  if(width*height<=1_000_000) {
    const offset=Buffer.from(data.buffer).indexOf(Buffer.from([0x44,0x89,0x88]))
    assert(offset>0)
    const setEnd=ticks=>{
      const copy=data.slice()
      new DataView(copy.buffer).setFloat64(offset+3,ticks,false)
      return Clip.open(new Blob([copy]))
    }
    const last=clip.packets.at(-1).time
    const quick=await setEnd(last+0.25)
    assert.equal(quick.duration,last+1)
    if(last>0) {
      assert.equal((await setEnd(last-0.25)).duration,last+1)
      await assert.rejects(setEnd(last-1))
    }
    for(const end of [0,-1,NaN,Infinity]) await assert.rejects(setEnd(end))
  }
  const p=clip.packets[0]
  data[p.offset+5]=12
  await assert.rejects((await Clip.open(new Blob([data]))).frame(0))
  data[p.offset+5]=16
  data[p.offset+p.len-1]=1
  await assert.rejects((await Clip.open(new Blob([data]))).frame(0))
  const foreign=data.slice()
  const codec=Buffer.from(foreign.buffer).indexOf("ZMBV")
  assert(codec>0)
  foreign[codec]=1
  await assert.rejects(Clip.open(new Blob([foreign])))
}
console.log(JSON.stringify({width,height,packets:clip.packets.length,ticks:clip.duration,frames_checked:n,negative:mode==="negative",rgba_match:true}))
