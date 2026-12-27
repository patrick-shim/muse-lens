// Run with Node on each host using the same disposable directory.
// Only the first host uses "create". All other mounts may be read-only.
import { strict as assert } from 'node:assert'
import { lstatSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { isAbsolute, join } from 'node:path'

const [mode, root] = process.argv.slice(2)
assert.ok(['create', 'verify'].includes(mode) && isAbsolute(root))
assert.ok(lstatSync(root).isDirectory())
const folder = '사진-Café-原本'
const names = ['がぞう-ガ-照片-한글-📷.jpg', '뷰티-か\u3099-カ\u3099-Cafe\u0301-中文.jpg']
const dir = join(root, folder)
if (mode === 'create') {
  assert.equal(readdirSync(root).length, 0)
  mkdirSync(dir)
  for (const name of names) {
    writeFileSync(join(dir, name), Buffer.from(name), { flag: 'wx' })
  }
}
assert.ok(lstatSync(dir).isDirectory())
assert.deepEqual(readdirSync(root), [folder])
assert.deepEqual(readdirSync(dir).sort(), [...names].sort())
for (const name of names) {
  const path = join(dir, name)
  assert.ok(lstatSync(path).isFile())
  for (let pass = 0; pass < 2; pass++) assert.deepEqual(readFileSync(path), Buffer.from(name))
}
console.log(process.platform, 'exact listing and reopen passed', names.length)
