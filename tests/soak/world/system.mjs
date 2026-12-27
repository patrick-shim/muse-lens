// What differs between the systems that this runs on. Nothing else here asks for the system.
import { execFile } from 'node:child_process';
import { join } from 'node:path';
import { promisify } from 'node:util';

const run = promisify(execFile);
const windows = process.platform === 'win32';
// On Windows both come with Git. A plain `bash` there is that of another system inside it.
const git = (...path) => join(process.env.ProgramFiles ?? 'C:/Program Files', 'Git', ...path);

export const system = {
  /** Which half of the clients this system uses. The Mac one also serves on Linux. */
  clients: windows ? 'windows' : 'mac',
  program: (name) => (windows ? `${name}.exe` : name),
  bash: windows ? git('bin', 'bash.exe') : 'bash',
  openssl: windows ? git('usr', 'bin', 'openssl.exe') : 'openssl',
  /** For bash: folders with `/`, and words for a container that Git leaves as they are. */
  folder: (path) => path.replaceAll('\\', '/'),
  shell: { ...process.env, MSYS_NO_PATHCONV: '1', MSYS2_ARG_CONV_EXCL: '*' },
  /** What its browser needs here. On a Mac it leaves the keychain of the owner alone. */
  browser: { linux: ['--no-sandbox'], darwin: ['--use-mock-keychain'] }[process.platform] ?? [],
  /** Only the Mac app keeps a program that writes captions by itself. */
  captions: !windows,
  /** Ends a program and all it started, at once. */
  async killTree(pid) {
    if (windows) await run('taskkill', ['/PID', String(pid), '/T', '/F']);
    else process.kill(-pid, 'SIGKILL');
  },
  /** Ends the programs that run from exactly this file, never those of an installed app. It tells how many. */
  async killProgram(file) {
    let pids;
    if (windows) {
      const query = `Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -eq $env:SOAK_PROGRAM } | ForEach-Object { $_.ProcessId }`;
      const { stdout } = await run('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', query], { env: { ...process.env, SOAK_PROGRAM: file } });
      pids = stdout.split(/\s+/).filter(Boolean).map(Number);
    } else {
      const { stdout } = await run('ps', ['-axo', 'pid=,command=']);
      pids = stdout.split('\n').filter((line) => line.includes(file)).map((line) => parseInt(line, 10));
    }
    for (const pid of pids) process.kill(pid, 'SIGKILL');
    return pids.length;
  },
};
