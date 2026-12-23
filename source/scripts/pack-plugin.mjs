import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { crc32 } from 'node:zlib'

const [folder, module, output] = process.argv.slice(2)
if (!folder || !module || !output) {
  console.error('usage: node scripts/pack-plugin.mjs <plugin folder> <module.wasm> <output.cwplugin>')
  process.exit(2)
}
const entries = [['plugin.json', readFileSync(join(folder, 'plugin.json'))], ['plugin.wasm', readFileSync(module)]]
const catalogs = join(folder, 'locales')
if (existsSync(catalogs)) {
  for (const name of readdirSync(catalogs).filter(name => name.endsWith('.json')).sort()) {
    entries.push(['locales/' + name, readFileSync(join(catalogs, name))])
  }
}
const manifest = JSON.parse(entries[0][1])
const author = manifest.author
if (author !== undefined && (typeof author !== 'string' || !author || author.trim() !== author ||
    [...author].length > 64 || /[\p{Cc}\u061c\u200b-\u200f\u2028-\u202e\u2060\u2066-\u2069\ufeff]/u.test(author))) {
  console.error('plugin.json has an invalid author')
  process.exit(1)
}
const requires = manifest.requires
if (requires !== undefined && (typeof requires !== 'string' || !/^(0|[1-9]\d{0,5})(\.(0|[1-9]\d{0,5})){2}$/.test(requires))) {
  console.error('plugin.json has an invalid requires')
  process.exit(1)
}
if ([2, 3].includes(manifest.format) ? requires === undefined : requires !== undefined) {
  console.error('plugin.json requires is mandatory with formats 2 and 3 and forbidden with format 1')
  process.exit(1)
}
if (manifest.help !== undefined && manifest.format !== 3) {
  console.error('plugin.json help requires format 3')
  process.exit(1)
}
for (const setting of manifest.settings ?? []) {
  if (setting.presentation !== undefined && (setting.type !== 'choice' || setting.presentation !== 'segmented')) {
    console.error('plugin.json has an invalid setting presentation')
    process.exit(1)
  }
}
const crate = join(folder, 'Cargo.toml')
if (existsSync(crate)) {
  let inside = false
  let declared
  for (const line of readFileSync(crate, 'utf8').split(/\r?\n/)) {
    const section = line.match(/^\s*\[([^\]]+)\]\s*$/)
    if (section) inside = section[1].trim() === 'package'
    else if (inside) declared ??= line.match(/^\s*version\s*=\s*"([^"]*)"/)?.[1]
  }
  if (declared !== undefined && declared !== manifest.version) {
    console.error(`plugin.json has version ${manifest.version} but Cargo.toml has ${declared}`)
    process.exit(1)
  }
}
const parts = []
const directory = []
let offset = 0
for (const [name, data] of entries) {
  const label = Buffer.from(name)
  const sum = crc32(data)
  const local = Buffer.alloc(30)
  local.writeUInt32LE(0x04034b50, 0)
  local.writeUInt16LE(20, 4)
  local.writeUInt16LE(0x0800, 6)
  local.writeUInt32LE(0x00210000, 10)
  local.writeUInt32LE(sum, 14)
  local.writeUInt32LE(data.length, 18)
  local.writeUInt32LE(data.length, 22)
  local.writeUInt16LE(label.length, 26)
  const central = Buffer.alloc(46)
  central.writeUInt32LE(0x02014b50, 0)
  central.writeUInt16LE(20, 4)
  central.writeUInt16LE(20, 6)
  central.writeUInt16LE(0x0800, 8)
  central.writeUInt32LE(0x00210000, 12)
  central.writeUInt32LE(sum, 16)
  central.writeUInt32LE(data.length, 20)
  central.writeUInt32LE(data.length, 24)
  central.writeUInt16LE(label.length, 28)
  central.writeUInt32LE(offset, 42)
  parts.push(local, label, data)
  directory.push(central, label)
  offset += local.length + label.length + data.length
}
const index = Buffer.concat(directory)
const end = Buffer.alloc(22)
end.writeUInt32LE(0x06054b50, 0)
end.writeUInt16LE(entries.length, 8)
end.writeUInt16LE(entries.length, 10)
end.writeUInt32LE(index.length, 12)
end.writeUInt32LE(offset, 16)
writeFileSync(output, Buffer.concat([...parts, index, end]))
console.log(output + ' ' + (offset + index.length + end.length) + ' bytes, ' + entries.map(([name]) => name).join(', '))
