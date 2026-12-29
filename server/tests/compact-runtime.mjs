// Prepare production statements verbatim. psql runs inside the disconnected fixture.
import {readFileSync, readdirSync} from 'node:fs';
const read = path => readFileSync(path,'utf8');
const pg = 'crates/postgres/';
let count = 0;
const texts=readdirSync(pg+'src',{recursive:true}).filter(f=>f.endsWith('/statements.rs')).sort()
  .map(file=>[file,file.split('/').at(-2),read(pg+'src/'+file)]);
texts.push(['base/idempotency.rs','idempotency',read(pg+'src/base/idempotency.rs')]);
for (const [file,module,text] of texts) {
  const statements=[...text.matchAll(/\bconst (\w+): &str =\s*"((?:[^"\\]|\\.)+)";/g)]
    .map(([all,name,sql])=>[all,name,sql.replace(/\\(.)/g,'$1')]);
  if (!statements.length || statements.length!==text.split(/\bconst \w+: &str/).length-1)
    throw Error('Unrecognized SQL in '+file);
  for(const [,name,sql] of statements){
    console.log(sql.startsWith('LOCK TABLE') ? sql+';' : 'PREPARE '+module+'_'+name+' AS '+sql+';');
    count++;
  }
}
for (const dir of ['asset_declaration','asset_history']) {
  for(const file of readdirSync(pg+'sql/compact/'+dir).filter(f=>f.endsWith('.sql')).sort()){
    console.log('PREPARE '+file.slice(0,-4)+' AS '+read(pg+'sql/compact/'+dir+'/'+file)+';');
    count++;
  }
}
console.log('PREPARE offers AS '+read(pg+'sql/compact/caption_offers.sql')+';');
console.error('Checking '+(count+1)+' statements');
console.log(read('tests/fixtures/compact-runtime.sql'));
