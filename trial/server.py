import os, re, subprocess, sys, time, pexpect
name, where = sys.argv[1:3]
HOST = '192.168.0.10'; T = os.path.expanduser('~/trial')
here = os.path.dirname(os.path.abspath(__file__))
problems = []
class Out:
    def write(self, s): sys.stdout.write(re.sub(r'AGE-SECRET-KEY-[0-9A-Z]{8,}', 'AGE-SECRET-KEY-(hidden)', s))
    def flush(self): sys.stdout.flush()
PROMPT = r'ann@muse:[^\n]*\$ $'
class Login:
    def __init__(self):
        print('\n######## sign in', flush=True)
        self.p = pexpect.spawn('ssh', ['-tt', '-i', T + '/key', '-o', 'StrictHostKeyChecking=no', '-o', 'ServerAliveInterval=15', 'ann@' + HOST],
            encoding='utf-8', codec_errors='replace', timeout=60, dimensions=(50, 160), env={**os.environ, 'TERM': 'dumb'})
        self.p.expect(PROMPT); self.p.logfile_read = Out()
    def run(self, line, timeout=300, answers=()):
        """Types a line and answers what is asked; returns what was shown."""
        print(f'\n>>> {line}', flush=True)
        self.p.sendline(line); seen = ''; t = time.time()
        while True:
            i = self.p.expect([PROMPT, r'(?i)password[^\n]*: ?$', r'\[Y/n\] ?$', pexpect.TIMEOUT, pexpect.EOF] + [a for a, _ in answers], timeout=timeout)
            seen += self.p.before + (self.p.after if isinstance(self.p.after, str) else '')
            if i == 0: break
            if i == 1: self.p.sendline('home-pass-1')
            elif i == 2: self.p.sendline('y')
            elif i >= 5:
                a = answers[i - 5][1]; self.p.sendline(a(seen) if callable(a) else a)
            else: problems.append(f'no answer: {line}'); print('!!!! TIMEOUT/EOF', flush=True); self.p.sendcontrol('c'); break
        print(f'\n<<< {time.time() - t:.0f}s', flush=True)
        return seen
    def close(self): self.p.sendline('exit'); self.p.close()

distro = 'debian' if name.startswith('debian') else 'ubuntu'
oneline = 'curl -fsSL https://github.com/patrick-shim/muse-lens/releases/latest/download/install-server.sh | bash -s -- --photos /mnt/photos'
s = Login()
s.run('command -v curl git age docker; timedatectl | head -4')
s.run(oneline)                                                      # without Docker: what does it say?
for line in f'''sudo apt update
sudo apt install ca-certificates curl
sudo install -m 0755 -d /etc/apt/keyrings
sudo curl -fsSL https://download.docker.com/linux/{distro}/gpg -o /etc/apt/keyrings/docker.asc
sudo chmod a+r /etc/apt/keyrings/docker.asc
echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/{distro} $(. /etc/os-release && echo "$VERSION_CODENAME") stable" | sudo tee /etc/apt/sources.list.d/docker.list
sudo apt update
sudo apt install docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin'''.split('\n'): s.run(line, 600)
s.run('sudo usermod -aG docker "$USER"')
s.run(oneline)                                                      # not signed out yet
s.close(); s = Login()
s.run('docker ps'); s.run('docker compose version')
if where == 'disk':
    s.run(oneline)                                                  # no photo folder yet
    s.run('sudo mkdir -p /mnt/photos && sudo chown "$USER" /mnt/photos')
else:
    s.run('sudo apt install cifs-utils'); s.run('id -u')
    s.run("printf 'username=family\\npassword=nas-pass-1\\n' | sudo tee /etc/nas-login >/dev/null; sudo chmod 600 /etc/nas-login")
    s.run("echo '//192.168.0.1/photos /mnt/photos cifs credentials=/etc/nas-login,uid=1000,gid=1000,_netdev,nofail 0 0' | sudo tee -a /etc/fstab")
    s.run('sudo mkdir -p /mnt/photos && sudo mount /mnt/photos'); s.run('ls -la /mnt/photos; mount | grep cifs')
six = lambda seen: re.findall(r'AGE-SECRET-KEY-[0-9A-Z]+', seen)[-1][-6:]
def install(first='y'):
    return s.run(oneline, 1500, [(r'\[y/N\][^\n]*$|\(y/n\)[^\n]*$|\[y/n\][^\n]*$|[Tt]ype y[^\n]*: ?$', first),
        (r'(?i)press Enter[^\n]*$', ''), (r'(?i)last six[^\n]*$', six)])
install('n')
install()
s.run('cat ~/muselens/settings/admin_password')
s.run('docker ps --all')
s.run(oneline, 900)                                                 # the same line again
password = subprocess.run(['ssh', '-i', T + '/key', 'ann@' + HOST, 'cat ~/muselens/settings/admin_password'], capture_output=True, text=True).stdout.strip()
open(T + '/password', 'w').write(password)
import shutil; shutil.copy(here + '/browser.mjs', T)
print('\n######## browser', flush=True)
if subprocess.run(['node', T + '/browser.mjs', f'http://{HOST}:8081', password], cwd=T).returncode: problems.append('browser')
for line in ['~/muselens/bin/muselens-ops recovery-key', "systemctl list-timers 'muselens-*' --no-pager", 'journalctl -u muselens-update --since -1h --no-pager | tail -20',
    '~/muselens/bin/muselens-ops backup --scheduled', 'ls -la ~/muselens ~/muselens/backups /mnt/photos', 'docker exec muselens-backend-1 muselens server report | head -60', 'free -m; df -h /; docker stats --no-stream']: s.run(line, 600)
if where == 'nas':
    s.run("echo '//192.168.0.1/backup /mnt/nas-backup cifs credentials=/etc/nas-login,uid=1000,gid=1000,_netdev,nofail 0 0' | sudo tee -a /etc/fstab; sudo mkdir -p /mnt/nas-backup && sudo mount /mnt/nas-backup; mkdir -p /mnt/nas-backup/muselens")
    for line in ["echo 'MUSELENS_BACKUP_COPY_DIR=/mnt/nas-backup/muselens' >> ~/muselens/settings/operator.env", '~/muselens/bin/muselens-ops backup-copies --mark',
        '~/muselens/bin/muselens-ops backup-copies --now', '~/muselens/bin/muselens-ops backup-copies']: s.run(line, 600)
print('\n######## restart the computer', flush=True)
s.p.sendline('sudo reboot'); 
try: s.p.expect('assword.*: ?$', timeout=10); s.p.sendline('home-pass-1'); s.p.expect(pexpect.EOF, timeout=60)
except Exception: pass
time.sleep(20)
for i in range(60):
    if subprocess.run(['curl', '-fsS', '-m', '3', '-o', '/dev/null', f'http://{HOST}:8081/healthz']).returncode == 0: print('answers after', 20 + i * 5, 's'); break
    time.sleep(5)
else: problems.append('not back after a restart')
s = Login()
s.run('docker ps --all; ls -la /mnt/photos; uptime'); s.run("systemctl list-timers 'muselens-*' --no-pager; systemctl --failed --no-pager")
s.run('docker exec muselens-backend-1 muselens server archive check', 300)
s.close()
print('\nPROBLEMS:', problems); sys.exit(bool(problems))
