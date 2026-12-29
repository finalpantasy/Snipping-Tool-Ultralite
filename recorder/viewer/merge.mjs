import {readFileSync} from "node:fs"
import {runInThisContext} from "node:vm"
import assert from "node:assert/strict"
const core=readFileSync(process.argv[2],"utf8").match(/<script id="ul-core">([\s\S]+?)<\/script>/)[1]
const Clip=runInThisContext(core+"; ULClip")
const clip=new Clip(new Blob([]))
clip.full={x:0,y:0,w:3840,h:2160}
const none={x:0,y:0,w:0,h:0}
const updates=[clip.full,{x:12,y:300,w:40,h:15},none,{x:15,y:292,w:100,h:10},none,clip.full,none]
clip.packets=updates.map((_,i)=>({anchor:i<5?0:5}))
clip.decode=async i=>{clip.current=i;return updates[i]}
assert.deepEqual(await clip.frame(0),clip.full)
assert.deepEqual(await clip.frame(3),{x:12,y:292,w:103,h:23})
assert.deepEqual(await clip.frame(4),none)
assert.deepEqual(await clip.frame(6),clip.full)
assert.deepEqual(await clip.frame(1),clip.full)
console.log("Coalesced a multi-frame update. Checked independent edges, idle time, key resets and backwards seeking.")
