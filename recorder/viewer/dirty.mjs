// Reproduce a slow display. A later update must include every change since the last paint.
import {openAsBlob, readFileSync} from "node:fs"
import {runInThisContext} from "node:vm"
import assert from "node:assert/strict"
const [viewer,input]=process.argv.slice(2)
const core=readFileSync(viewer,"utf8").match(/<script id="ul-core">([\s\S]+?)<\/script>/)[1]
const Clip=runInThisContext(core+"; ULClip")
const clip=await Clip.open(await openAsBlob(input))
const surface=Buffer.alloc(clip.rgba.byteLength)
const video=Buffer.from(clip.rgba.buffer)
const w=clip.width,h=clip.height
let areas=0,old=0,calls=0,late=0,lateSaved=0
async function submit(target) {
  const gap=target-clip.current
  const {x,y,w:dx,h:dy}=await clip.frame(target)
  assert(x>=0 && y>=0 && x+dx<=w && y+dy<=h)
  const area=dx*dy
  for(let row=y;row<y+dy;row++) {
    const left=(w*row+x)*4
    video.copy(surface,left,left,left+dx*4)
  }
  assert.equal(Buffer.compare(surface,video),0,"incomplete damage at image "+target)
  if (gap>1) {
    late++
    if(area<w*h) lateSaved++
  }
  calls++
  areas+=area
  old+=gap>1?w*h:area
}
await submit(0)
for(let n=0;clip.current<clip.packets.length-1;n++){
  const target=Math.min(clip.packets.length-1,clip.current+[2,1,4,3,1,2][n%6])
  await submit(target)
}
const summary={frames:clip.packets.length,canvas_calls:calls,late_calls:late,
  late_partial_calls:lateSaved,area_before:old,area_after:areas,area_saved_pct:100-100*areas/old}
console.log(JSON.stringify(summary))
assert(lateSaved>0,"catch-up always repaints the entire 4K picture")
assert(areas<old*.65,"expected at least a 35% reduction for this desktop recording")
await submit(1)
await submit(2)
console.log("Every submitted rectangle reconstructed the complete display.")
