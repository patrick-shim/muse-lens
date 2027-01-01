// Only the owned disconnected fixture. No PostgreSQL listener, port or user DSN.
import {spawn, execFileSync} from 'node:child_process';
import {mkdtempSync, chmodSync, rmdirSync, existsSync, writeFileSync, unlinkSync} from 'node:fs';
import {connect, createServer} from 'node:net';
import {once} from 'node:events';
const id=process.argv[2];
const setup=process.argv[3]==='--setup';
if (!/^[0-9a-f]{64}$/.test(id)) throw Error('Invalid fixture ID');
const inspect=()=>execFileSync('docker',['inspect','-f','{{index .Config.Labels "muselens.test"}} {{.HostConfig.NetworkMode}}',id],{encoding:'utf8'}).trim();
if(inspect()!=='compact-library none') throw Error('Not a compact test container');
const socketIn=setup
  ? String.raw`use IO::Socket::INET; sub database { IO::Socket::INET->new(PeerAddr=>'127.0.0.1',PeerPort=>5432,Proto=>'tcp') }`
  : String.raw`use IO::Socket::UNIX; sub database { IO::Socket::UNIX->new(Peer=>'/var/run/postgresql/.s.PGSQL.5432') }`;
// It reaches the database once its client says something, so it can wait for one that comes later.
const program=String.raw`
use strict;
use IO::Select;
${socketIn}
exit unless sysread(STDIN,my $first,65536);
my $pg=database() or die "socket";
syswrite($pg,$first);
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
// The socket of the database itself, where the computer can reach it. Else a relay for each connection.
const near=process.env.MUSELENS_FIXTURE_SOCKETS;
const answers=(path)=>new Promise(resolve=>{
  const socket=connect(path,()=>{socket.destroy();resolve(true)});
  socket.on('error',()=>resolve(false));
});
const direct=!setup&&Boolean(near)&&await answers(near+'/.s.PGSQL.5432');
const directory=direct?near:mkdtempSync('/tmp/muselens-sqlx-');
if(!direct)chmodSync(directory,0o700);
const channels=new Map();
// To start one in the container takes longer than most tests, so a few always wait.
const waiting=[];
let ending=false;
const relay=()=>{
  const child=spawn('docker',['exec','-i',id,'perl','-e',program],{stdio:['pipe','pipe','inherit']});
  child.ended=once(child,'close');
  child.stdin.on('error',()=>{});
  return child;
};
const refill=()=>{while(!ending&&waiting.length<4)waiting.push(relay())};
const server=createServer(socket=>{
  const child=waiting.shift()??relay();
  refill();
  channels.set(socket,child);
  child.stdin.on('error',()=>socket.destroy());
  socket.on('error',()=>socket.destroy());
  socket.pipe(child.stdin);
  child.stdout.pipe(socket);
  socket.on('close',()=>child.stdin.end());
  child.ended.then(()=>{channels.delete(socket);socket.destroy()});
});
let runner;
let ca;
for(const signal of ['SIGTERM','SIGINT']) process.once(signal,()=>runner?.kill(signal));
try {
  if(setup){
    const state=execFileSync('docker',['exec',id,'psql','-XqAtw','-U','postgres','-d','muselens_db','-c',
      "SELECT current_setting('listen_addresses')='127.0.0.1' AND current_setting('ssl')='on' AND NOT EXISTS(SELECT FROM pg_class WHERE relnamespace='public'::regnamespace)"],{encoding:'utf8'}).trim();
    if(state!=='t')throw Error('Not an empty isolated TLS fixture');
    ca=directory+'/ca.crt';
    writeFileSync(ca,execFileSync('docker',['exec',id,'sh','-c','cat "$PGDATA/ca.crt"']),{mode:0o600});
    server.listen(0,'127.0.0.1');
  }else if(!direct)server.listen(directory+'/.s.PGSQL.5432');
  if(!direct){
    await once(server,'listening');
    refill();
  }
  const suites = setup ? [
    ['-p','muselens-postgres','--lib','base::setup::tests::compact_setup_contract','--','--ignored','--exact'],
  ] : process.argv[3] === '--media' ? [
    ['-p','muselens-http','--features','integration-tests','--test','compact_media','compact_media_publication_contract','--','--ignored','--exact'],
  ] : process.argv[3] === '--arrivals' ? [
    ['-p','muselens-http','--features','integration-tests','--test','compact_media','arrivals::','--','--ignored'],
  ] : process.argv[3] === '--slides' ? [
    ['-p','muselens-http','--features','integration-tests','--test','compact_media','before::a_changed_post_keeps_its_photos','--','--ignored','--exact'],
  ] : process.argv[3] === '--byhand' ? [
    ['-p','muselens-http','--features','integration-tests','--test','compact_media','before::the_owner_changes_the_nas_by_hand','--','--ignored','--exact'],
  ] : process.argv[3] === '--crowd' ? [
    ['-p','muselens-http','--features','integration-tests','--test','compact_media','crowd::no_photo_is_lost_between_computers','--','--ignored','--exact'],
  ] : process.argv[3] === '--restored' ? [
    ['-p','muselens-http','--features','integration-tests','--test','compact_media','before::restored::a_restored_database_follows_the_archive','--','--ignored','--exact'],
  ] : process.argv[3] === '--cuts' ? [
    ['-p','muselens-http','--features','integration-tests','--test','compact_media','cuts::'+process.argv[4],'--','--ignored','--exact','--nocapture'],
  ] : process.argv[3] === '--before' ? [
    ['-p','muselens-http','--features','integration-tests','--test','compact_media','before::the_nas_is_checked_before_a_collection','--','--ignored','--exact'],
  ] : process.argv[3] === '--operators' ? [
    ['-p','muselens-ops','--test','compact_roles','--','--ignored'],
  ] : [
    ['-p','muselens-postgres','--test','compact_runtime','compact_repository_runtime_contracts','--','--ignored','--exact'],
    ['-p','muselens-postgres','--test','compact_pace','--','--ignored'],
    ['-p','muselens-http','--lib','web_v1::tests::compact_http::compact_http_contract','--','--ignored','--exact'],
    ['-p','muselens-postgres','--test','compact_library','--','--ignored'],
    ['-p','muselens-media','--test','mover_database','--','--ignored','--test-threads=1'],
    ['-p','muselens-postgres','--test','compact_discovery','--','--ignored'],
    ['-p','muselens-postgres','--test','app_settings','--','--ignored'],
    ['-p','muselens-postgres','--test','chosen','--','--ignored'],
    ['-p','muselens-postgres','--test','rota','--','--ignored'],
    ['-p','muselens-postgres','--test','phones','--','--ignored'],
    ['-p','muselens-postgres','--test','computers','--','--ignored'],
    ['-p','muselens-postgres','--test','gallery','--','--ignored','--test-threads=1'],
    // Changes the active configuration that the suites above share.
    ['-p','muselens-postgres','--test','compact_runtime','uncertain_photos_are_switched_on_and_back','--','--ignored','--exact'],
    // Add archives of their own, so they come last.
    ['-p','muselens-postgres','--test','web_views','--','--ignored','--test-threads=1'],
    ['-p','muselens-media','--features','decoders','--test','library_check','--','--ignored'],
  ].filter((args)=>process.argv[3]!=='--typed'||!process.argv[4]||args.includes(process.argv[4]));
  if(!suites.length)throw Error('No such suite');
  // Nothing is collected at night. So the tests stand where it is noon now, whenever they run.
  const west=new Date().getUTCHours()-12;
  const zone=`Etc/GMT${west<0?'-':'+'}${Math.abs(west)}`;
  for (const args of suites) {
    runner=spawn('cargo',['test','--offline','--locked',...args],{
      stdio:'inherit',env:{...process.env,MUSELENS_COMPACT_FIXTURE_SOCKET:directory,MUSELENS_TIME_ZONE:zone,
        ...(setup?{MUSELENS_COMPACT_SETUP_PORT:String(server.address().port),MUSELENS_COMPACT_SETUP_CA:ca}:{})}});
    const [status]=await once(runner,'exit');
    process.exitCode=status??1;
    if(process.exitCode) break;
  }
} finally {
  ending=true;
  const ended=server.listening?once(server,'close'):undefined;
  server.close();
  const left=[...channels.values(),...waiting];
  for(const socket of channels.keys())socket.destroy();
  for(const child of left)child.stdin.end();
  await Promise.all([ended,...left.map(child=>child.ended)]);
  if(ca)unlinkSync(ca);
  if(!direct){
    rmdirSync(directory);
    if(existsSync(directory))throw Error('Fixture socket cleanup failed');
  }
}
