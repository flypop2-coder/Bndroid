// Rebuild the launcher atlas with Node and @resvg/resvg-js 2.6.2.
// The phone image uses little-endian ARGB4444. Android uses the full PNG.
const fs = require("node:fs")
const path = require("node:path")
const { Resvg } = require("@resvg/resvg-js")
const root = path.resolve(__dirname, "..")
const dir = path.join(root, "crates/bndr-ui/assets/alpine")
const art = fs.readFileSync(path.join(dir, "icons.svg"))
function render(width) {
    return new Resvg(art, {fitTo: {mode: "width", value: width}, font: {loadSystemFonts: false}}).render()
}
const raster = render(640)
const rgba = raster.pixels
if (raster.height !== 80 || rgba.length !== 640 * 80 * 4) throw Error("Bad icon geometry")
const raw = Buffer.alloc(640 * 80 * 2)
for (let i = 0; i < rgba.length; i += 4) {
    const a = rgba[i + 3]
    const channel = n => a === 0 ? 0 : Math.min(15, Math.round(15 * rgba[i + n] / a))
    raw.writeUInt16LE((Math.round(a / 17) << 12) | channel(0) << 8 | channel(1) << 4 | channel(2), i / 2)
}
fs.writeFileSync(path.join(dir, "icons.argb4444"), raw)
fs.writeFileSync(path.join(root, "user/app-manager/preview/assets/launcher_icons.png"), render(1024).asPng())
