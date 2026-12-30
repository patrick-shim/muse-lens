// Asks PostgreSQL how it would run each statement of the server in a grown library, and names
// those that read a whole table, or all of an index of one. Such a statement works on the day it
// is written and gets slower with every photo.
//   node tests/compact-plans.mjs ask    the questions, for psql
//   node tests/compact-plans.mjs read   its answers, from psql
import { readFileSync, readdirSync } from 'node:fs';

// Tables with a row or more for each photo, or for each post of each run.
const LARGE = ['photos', 'photo_locations', 'photo_hashes', 'post_photos', 'posts', 'captions', 'receipts', 'processing_tasks', 'events', 'job_posts'];
// What may read one, and why. An entry that no longer does has to go.
const MAY = JSON.parse(readFileSync('tests/fixtures/compact-plans.json', 'utf8'));

// Where the statements are. The other crates have some in their tests only.
const SOURCES = ['crates/postgres/src', 'crates/ops/src'];
const pg = 'crates/postgres/';
const read = (path) => readFileSync(path, 'utf8');
const STATEMENT = /^\s*(--[^\n]*\n\s*)*\(?\s*(?:SELECT|WITH|INSERT|UPDATE|DELETE|select|with|insert|update|delete)\s/;

// Every text in the Rust sources that begins like a statement, whatever becomes of it there.
// Its name is that of the constant it is, or of the function around it.
function inRust() {
  const TEXT = String.raw`(?:r(#*)"[^]*?"\1|"(?:[^"\\]|\\[^])*")`;
  const plain = (text) => (text[0] === 'r' ? text.replace(/^r#*"|"#*$/g, '') : text.slice(1, -1).replace(/\\\n\s*/g, '').replace(/\\n/g, '\n').replace(/\\([^])/g, '$1'));
  const sources = SOURCES.flatMap((folder) => readdirSync(folder, { recursive: true }).filter((file) => file.endsWith('.rs')).sort()
    .map((file) => ({ file: folder.startsWith(pg) ? file : `${folder.split('/')[1]}/${file}`, text: read(`${folder}/${file}`).split(/#\[cfg\(test\)\]\s*mod /)[0] })));
  // concat!(…) and the macro of the reopened posts put files and texts together.
  const joined = (text) => text
    .replace(/candidates!\(\s*"([^"]+)"\s*,?\s*\)/g, 'concat!(include_str!("../sql/compact/reopened/candidates.sql"),include_str!("$1"))')
    .replace(new RegExp(String.raw`concat!\(((?:\s*(?:include_str!\("[^"]+"\)|"(?:[^"\\]|\\[^])*"),?)+\s*)\)`, 'g'), (_, parts) =>
      JSON.stringify([...parts.matchAll(/include_str!\("([^"]+)"\)|("(?:[^"\\]|\\[^])*")/g)]
        .map(([, file, part]) => (file ? read(pg + file.replace(/^(\.\.\/)+/, '')) : plain(part))).join('')));
  const named = (text) => Object.fromEntries([...[...text.matchAll(/const (\w+): [ui]\d+ = ([\d_]+);/g)].map(([, name, number]) => [name, number.replaceAll('_', '')]), ...[...text.matchAll(new RegExp(String.raw`(?:const|let) (\w+)(?:: &str)?\s*=\s*(?:format!\(\s*)?(${TEXT})`, 'g'))].map(([, name, part]) => [name, plain(part)])]);
  // The beginning of the day, which the server writes with the time zone of its settings.
  const midnight = /fn midnight\(\)[^]*?format!\(\s*"([^"]+)"/.exec(read(`${pg}src/base/reading.rs`))[1].replaceAll('{zone}', 'Asia/Seoul');
  for (const source of sources) source.text = joined(source.text).replace(/= midnight\(\);/g, `= "${midnight}";`);
  const everywhere = named(sources.map(({ text }) => text).join('\n'));
  const statements = [];
  for (const { file, text } of sources) {
    const parts = { ...everywhere, ...named(text) };
    const fill = (sql) => sql.replace(/\{(\w+)\}/g, (all, name) => (parts[name] === undefined ? all : fill(parts[name])));
    const counts = {};
    let around = '';
    let given = '';
    for (const [, name, constant, sql] of text.matchAll(new RegExp(String.raw`//[^\n]*|\bfn (\w+)|(?:const|let) (\w+)(?=(?:: &str)?\s*=\s*(?:format!\(\s*)?r?#*")|(${TEXT})|'(?:\\.|[^\\'\n])'`, 'g'))) {
      if (name) around = name;
      if (constant) given = constant;
      if (!sql) continue;
      const is = given;
      given = '';
      // A part of other statements is planned with them.
      if (!STATEMENT.test(plain(sql)) || (is && text.includes(`{${is}}`))) continue;
      const called = /^[A-Z]/.test(is) ? is : around;
      counts[called] = (counts[called] ?? 0) + 1;
      statements.push([`${file} ${called}${counts[called] > 1 ? ` ${counts[called]}` : ''}`, fill(plain(sql))]);
    }
  }
  return statements;
}

if (process.argv[2] === 'ask') {
  const statements = [];
  for (const file of readdirSync(pg + 'sql/compact', { recursive: true }).filter((f) => f.includes('/') && f.endsWith('.sql')).sort())
    statements.push([file, read(`${pg}sql/compact/${file}`)]);
  for (const file of ['caption_offers.sql', 'catalog_page.sql']) statements.push([file, read(`${pg}sql/compact/${file}`)]);
  statements.push(...inRust());
  console.log('SET search_path=pg_catalog;');
  // How large the tables are, by what each index is ordered first, and which hold only some rows.
  console.log(`\\echo @@\nSELECT json_build_object(
    'rows',(SELECT json_object_agg(relname,reltuples) FROM pg_class WHERE relnamespace='library'::regnamespace AND relkind='r'),
    'partial',(SELECT json_agg(indexrelid::regclass::text) FROM pg_index WHERE indpred IS NOT NULL),
    'first',(SELECT json_object_agg(relname,substring(pg_get_indexdef(oid,1,true) FROM '\\w+(?=\\W*$)')) FROM pg_class WHERE relnamespace='library'::regnamespace AND relkind='i'));`);
  for (const [name, sql] of statements) {
    // Parts that Rust puts together, and what has no plan.
    if (!STATEMENT.test(sql)) continue;
    console.log(`\\echo @@${name}\nEXPLAIN (GENERIC_PLAN, FORMAT JSON) ${sql.trim().replace(/;$/, '')};`);
  }
} else {
  const found = {};
  const unplanned = [];
  let planned = 0;
  const [, sizes, ...answers] = read(0).split('@@');
  const { rows, partial, first } = JSON.parse(sizes);
  const kept = new Set(partial.map((name) => name.replace(/^library\./, '')));
  // Many rows that are found by an index are as slow as all of them.
  const most = (table, count) => count > 1000 && count > rows[table] / 5;
  for (const answer of answers) {
    const end = answer.indexOf('\n');
    const name = answer.slice(0, end);
    if (!answer.slice(end).trim()) {
      unplanned.push(name);
      continue;
    }
    planned += 1;
    const tables = new Set();
    (function walk(node, table, limited) {
      const name = node['Relation Name'] ?? table;
      const type = node['Node Type'];
      const count = node['Plan Rows'];
      const found = new RegExp(`\\b${first[node['Index Name']]}\\b`).test(node['Index Cond'] ?? '');
      const all =
        type === 'Seq Scan' ||
        (type === 'Bitmap Index Scan' && most(name, count)) ||
        // The rows of a partial index can be few. Those are all it is there for. In another one, all
        // are read that a filter drops, or a condition on a later column, up to what a LIMIT wants.
        (/^Index/.test(type) && !found && (count > 1000 || ((node.Filter || node['Index Cond']) && !limited && !kept.has(node['Index Name']))));
      if (all && LARGE.includes(name)) tables.add(name);
      for (const child of node.Plans ?? []) walk(child, name, type === 'Limit' || (limited && type !== 'Aggregate'));
    })(JSON.parse(answer.slice(end))[0].Plan);
    if (tables.size) found[name] = [...tables].sort();
  }
  const wrong = [
    ...Object.entries(found).flatMap(([name, tables]) => tables.filter((table) => !MAY[name]?.reads?.includes(table)).map((table) => `${name} reads all of ${table}`)),
    ...Object.entries(MAY).flatMap(([name, { reads = [] }]) => reads.filter((table) => !found[name]?.includes(table)).map((table) => `${name} no longer reads all of ${table}: take that out of compact-plans.json`)),
    ...Object.entries(MAY).filter(([name, { reads }]) => !reads && !unplanned.includes(name)).map(([name]) => `${name} has a plan now: take it out of compact-plans.json`),
    ...unplanned.filter((name) => !MAY[name]).map((name) => `${name} has no plan`),
  ];
  console.log(`${planned} statements planned`);
  for (const line of wrong) console.error(line);
  if (wrong.length || planned < 250) process.exit(1);
}
