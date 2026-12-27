// Only the owned disconnected fixture. No PostgreSQL listener, port or user DSN.
import {spawn, execFileSync} from 'node:child_process';
import {mkdtempSync, chmodSync, rmdirSync, existsSync, writeFileSync, unlinkSync} from 'node:fs';
import {createServer} from 'node:net';
import {once} from 'node:events';
const id=process.argv[2];
const setup=process.argv[3]==='--setup';
if (!/^[0-9a-f]{64}$/.test(id)) throw Error('Invalid fixture ID');
const inspect=()=>execFileSync('docker',['inspect','-f','{{index .Config.Labels "scrapper.test"}} {{.HostConfig.NetworkMode}}',id],{encoding:'utf8'}).trim();
if(inspect()!=='compact-library none') throw Error('Not a compact test container');
const program=setup ? String.raw`
use strict;
use IO::Socket::INET;
use IO::Select;
my $pg=IO::Socket::INET->new(PeerAddr=>'127.0.0.1',PeerPort=>5432,Proto=>'tcp') or die "socket";
my $in=IO::Select->new(\*STDIN,$pg);
while(my @ready=$in->can_read(60)){
 for my $from (@ready){
   my $to=fileno($from)==fileno($pg)?\*STDOUT:$pg;
   my $n=sysread($from,my $buf,65536);
   exit unless $n;
   for(my $off=0; $off<$n;){
     my $written=syswrite($to,$buf,$n-$off,$off);
     exit unless $written;
     $off+=$written;
   }
 }
}
` : String.raw`
use strict;
use IO::Socket::UNIX;
use IO::Select;
my $pg=IO::Socket::UNIX->new(Peer=>'/var/run/postgresql/.s.PGSQL.5432') or die "socket";
my $in=IO::Select->new(\*STDIN,$pg);
while(my @ready=$in->can_read(60)){
 for my $from (@ready){
   my $to=fileno($from)==fileno($pg)?\*STDOUT:$pg;
   my $n=sysread($from,my $buf,65536);
   exit unless $n;
   for(my $off=0; $off<$n;){
     my $written=syswrite($to,$buf,$n-$off,$off);
     exit unless $written;
     $off+=$written;
   }
 }
}
`;
const directory=mkdtempSync('/tmp/scrapper-sqlx-');
chmodSync(directory,0o700);
const channels=new Map();
const server=createServer(socket=>{
  const child=spawn('docker',['exec','-i',id,'perl','-e',program],{stdio:['pipe','pipe','inherit']});
  channels.set(socket,child);
  child.stdin.on('error',()=>socket.destroy());
  socket.on('error',()=>socket.destroy());
  socket.pipe(child.stdin);
  child.stdout.pipe(socket);
  socket.on('close',()=>child.stdin.end());
  child.on('close',()=>{channels.delete(socket);socket.destroy()});
});
let runner;
let ca;
for(const signal of ['SIGTERM','SIGINT']) process.once(signal,()=>runner?.kill(signal));
try {
  if(setup){
    const state=execFileSync('docker',['exec',id,'psql','-XqAtw','-U','postgres','-d','instagram_scrapper_db','-c',
      "SELECT current_setting('listen_addresses')='127.0.0.1' AND current_setting('ssl')='on' AND NOT EXISTS(SELECT FROM pg_class WHERE relnamespace='public'::regnamespace)"],{encoding:'utf8'}).trim();
    if(state!=='t')throw Error('Not an empty isolated TLS fixture');
    ca=directory+'/ca.crt';
    writeFileSync(ca,execFileSync('docker',['exec',id,'sh','-c','cat "$PGDATA/ca.crt"']),{mode:0o600});
    server.listen(0,'127.0.0.1');
  }else server.listen(directory+'/.s.PGSQL.5432');
  await once(server,'listening');
  const suites = setup ? [
    ['-p','scrapper-postgres','--lib','compact_setup::tests::compact_setup_contract','--','--ignored','--exact'],
  ] : process.argv[3] === '--media' ? [
    ['-p','scrapper-http','--features','integration-tests','--test','compact_media','compact_media_publication_contract','--','--ignored','--exact'],
  ] : process.argv[3] === '--arrivals' ? [
    ['-p','scrapper-http','--features','integration-tests','--test','compact_media','arrivals::','--','--ignored'],
  ] : process.argv[3] === '--before' ? [
    ['-p','scrapper-http','--features','integration-tests','--test','compact_media','before::','--','--ignored'],
  ] : process.argv[3] === '--sync' ? [
    ['-p','scrapper-ops','--features','library-sync','--lib','library_sync::repository::tests::','--','--ignored'],
  ] : process.argv[3] === '--operators' ? [
    ['-p','scrapper-ops','--test','compact_roles','--','--ignored'],
  ] : [
    ['-p','scrapper-postgres','--test','compact_runtime','compact_repository_runtime_contracts','--','--ignored','--exact'],
    ['-p','scrapper-postgres','--test','compact_pace','--','--ignored'],
    ['-p','scrapper-http','--lib','web::compact_http::compact_http_contract','--','--ignored','--exact'],
    ['-p','scrapper-postgres','--test','compact_library','--','--ignored'],
    ['-p','scrapper-media','--test','mover_database','--','--ignored'],
    ['-p','scrapper-postgres','--test','compact_discovery','--','--ignored'],
    // Changes the active configuration that the suites above share.
    ['-p','scrapper-postgres','--test','compact_runtime','uncertain_photos_are_switched_on_and_back','--','--ignored','--exact'],
    // Adds a second archive, so it comes last.
    ['-p','scrapper-postgres','--test','web_views','--','--ignored','--test-threads=1'],
  ];
  for (const args of suites) {
    runner=spawn('cargo',['test','--offline','--locked',...args],{
      stdio:'inherit',env:{...process.env,SCRAPPER_COMPACT_FIXTURE_SOCKET:directory,
        ...(process.argv[3]==='--sync'?{PGHOST:directory,PGPORT:'5432',PGUSER:'instagram_runtime',PGDATABASE:'instagram_scrapper_db',PGSSLMODE:'disable'}:{}),
        ...(setup?{SCRAPPER_COMPACT_SETUP_PORT:String(server.address().port),SCRAPPER_COMPACT_SETUP_CA:ca}:{})}});
    const [status]=await once(runner,'exit');
    process.exitCode=status??1;
    if(process.exitCode) break;
  }
} finally {
  const ended=once(server,'close');
  server.close();
  for(const [socket,child] of channels){socket.destroy();child.stdin.end()}
  await Promise.all([ended,...Array.from(channels.values(),child=>once(child,'close'))]);
  if(ca)unlinkSync(ca);
  rmdirSync(directory);
  if(existsSync(directory))throw Error('Fixture socket cleanup failed');
}
