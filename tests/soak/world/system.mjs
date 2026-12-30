// What differs between the systems that this runs on. Nothing else here asks for the system.
import { execFile } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';
import { sleep } from './waiting.mjs';

const run = promisify(execFile);
const windows = process.platform === 'win32';
// On Windows both come with Git. A plain `bash` there is that of another system inside it.
const git = (...path) => join(process.env.ProgramFiles ?? 'C:/Program Files', 'Git', ...path);

export const system = {
  program: (name) => (windows ? `${name}.exe` : name),
  bash: windows ? git('bin', 'bash.exe') : 'bash',
  openssl: windows ? git('usr', 'bin', 'openssl.exe') : 'openssl',
  /** Which half of the clients of an older app this system uses. The Mac one also serves on Linux. */
  formerClients: windows ? 'windows' : 'mac',
  /** Where the app keeps its data. On Windows its storage takes no other place than one of this name. */
  data: (around) => (windows ? join(tmpdir(), `muselens-windows-qualification-${randomUUID()}`) : join(around, 'data')),
  /** For bash: folders with `/`, and words for a container that Git leaves as they are. */
  folder: (path) => path.replaceAll('\\', '/'),
  shell: { ...process.env, MSYS_NO_PATHCONV: '1', MSYS2_ARG_CONV_EXCL: '*' },
  /** Without it no program on Windows reaches the network. */
  least: windows ? { SystemRoot: process.env.SystemRoot } : {},
  /** What its browser needs here. On a Mac it leaves the keychain of the owner alone. */
  browser: { linux: ['--no-sandbox'], darwin: ['--use-mock-keychain'] }[process.platform] ?? [],
  /** Where the app has the models of the person check, beside its other parts. */
  processing: windows ? 'processing' : 'Resources/processing',
  /** Ends a program and all it started, at once. */
  async killTree(pid) {
    if (!windows) return void process.kill(-pid, 'SIGKILL');
    // An app that is gone already ended by itself, and that is an error here as well.
    process.kill(pid, 0);
    try {
      await run('taskkill', ['/PID', String(pid), '/T', '/F']);
    } catch (error) {
      await ended(pid, error);
    }
  },
  /** The MiB that a program and all it started have in use. Not on Windows, where it is not asked. */
  async memory(pid) {
    if (windows) return undefined;
    const { stdout } = await run('ps', ['-axo', 'pgid=,rss=']);
    const rows = stdout.trim().split('\n').map((line) => line.trim().split(/\s+/).map(Number));
    return Math.round(rows.filter(([group]) => group === pid).reduce((sum, [, kib]) => sum + kib, 0) / 1024);
  },
  /** How many files a program and all it started have open. Only on Linux. */
  async files(pid) {
    if (process.platform !== 'linux') return undefined;
    const { stdout } = await run('ps', ['-axo', 'pgid=,pid=']);
    const pids = stdout.trim().split('\n').map((line) => line.trim().split(/\s+/).map(Number)).filter(([group]) => group === pid);
    return pids.reduce((sum, [, one]) => { try { return sum + readdirSync(`/proc/${one}/fd`).length; } catch { return sum; } }, 0);
  },
  /** Ends the programs whose command has all these parts, never those of an installed app. It tells how many. */
  async killProgram(...parts) {
    const pids = await running(...parts);
    for (const pid of pids) {
      try {
        process.kill(pid, 'SIGKILL');
      } catch (error) {
        // It ended by itself meanwhile.
        if (error.code !== 'ESRCH') throw error;
      }
    }
    return pids.length;
  },
  /** They stay, but nothing in them moves any more. */
  async freezeProgram(...parts) {
    const pids = await running(...parts);
    for (const pid of pids) {
      if (!windows) process.kill(pid, 'SIGSTOP');
      else
        await run('powershell.exe', [
          '-NoProfile', '-NonInteractive', '-Command',
          `(Add-Type -PassThru -Name Freeze -Namespace Soak -MemberDefinition '[DllImport("ntdll.dll")] public static extern int NtSuspendProcess(IntPtr process);')::NtSuspendProcess((Get-Process -Id ${pid}).Handle)`,
        ]);
    }
    return pids.length;
  },
};

/**
 * `taskkill` also fails when one of the programs ended by itself meanwhile. It names each that it
 * could not end, in the language of the system. Only one that still runs is a failure.
 */
export async function ended(pid, error, seconds = 5) {
  const named = [pid, ...(error.stderr?.match(/\d+/g) ?? []).map(Number)].filter((one) => one > 0);
  for (const end = Date.now() + seconds * 1000; named.some(runs); await sleep(100)) if (Date.now() > end) throw error;
}
function runs(pid) {
  try {
    return process.kill(pid, 0);
  } catch (error) {
    // One that may not be asked is there.
    return error.code !== 'ESRCH';
  }
}

/** The programs whose command has all these parts. */
async function running(...parts) {
  if (windows) {
    const query = `Get-CimInstance Win32_Process | ForEach-Object { "$($_.ProcessId) $($_.ExecutablePath) $($_.CommandLine)" }`;
    const { stdout } = await run('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', `[Console]::OutputEncoding = [Text.Encoding]::UTF8; ${query}`], { maxBuffer: 1 << 26 });
    // Its browser starts its parts with quotes around a value: `--user-data-dir="C:\…"`.
    return having(stdout.replaceAll('"', ''), parts);
  }
  // The folder of the test has letters that `ps` shows as `?` in a session without a language.
  const LC_ALL = process.platform === 'darwin' ? 'en_US.UTF-8' : 'C.UTF-8';
  const { stdout } = await run('ps', ['-axo', 'pid=,command='], { env: { ...process.env, LC_ALL }, maxBuffer: 1 << 26 });
  return having(stdout, parts);
}
const having = (list, parts) =>
  list.split(/\r?\n/).filter((line) => parts.every((part) => line.includes(part))).map((line) => parseInt(line, 10));
