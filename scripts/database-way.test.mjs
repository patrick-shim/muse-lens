import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'

const repo = join(import.meta.dirname, '..')
const way = (folder, from, to) => {
  const script = `source "$1/server/scripts/database-way.sh"; database_way "$2" "$3" "$4" || echo none`
  const said = execFileSync('bash', ['-euc', script, 'bash', repo, folder, from, to], { encoding: 'utf8' })
  return said.split('\n').filter(Boolean)
}

test('a way may lead over several databases, as in the updater', () => {
  const folder = mkdtempSync(join(tmpdir(), 'muselens way-'))
  const id = letter => letter.repeat(64)
  const name = (from, to) => `${from.repeat(16)}-${to.repeat(16)}.sql`
  try {
    for (const [from, to] of [['a', 'b'], ['b', 'a'], ['b', 'c'], ['c', 'd']]) writeFileSync(join(folder, name(from, to)), '')
    assert.deepEqual(way(folder, id('a'), id('a')), [])
    assert.deepEqual(way(folder, id('a'), id('d')), [name('a', 'b'), name('b', 'c'), name('c', 'd')])
    assert.deepEqual(way(folder, id('d'), id('a')), ['none'])
    writeFileSync(join(folder, name('a', 'd')), '')
    assert.deepEqual(way(folder, id('a'), id('d')), [name('a', 'd')])
  } finally {
    rmSync(folder, { recursive: true })
  }
})

test('every database that a release can have leads to the present one and back', () => {
  const { version, schemas } = JSON.parse(readFileSync(join(repo, 'release.json'), 'utf8')).database
  const folder = join(repo, 'server/operations/sql/changes')
  for (const known of Object.values(schemas)) {
    assert.ok(!way(folder, known, schemas[version]).includes('none'), `${known} to the present one`)
    assert.ok(!way(folder, schemas[version], known).includes('none'), `the present one to ${known}`)
  }
})
