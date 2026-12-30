#!/usr/bin/env bash
# An empty Linux computer in a home network of its own; this machine is the router, the NAS and the PC.
set -euxo pipefail
mkdir -p ~/trial; cd ~/trial
sudo apt-get update -qq
sudo apt-get install -yqq qemu-system-x86 qemu-utils cloud-image-utils dnsmasq-base python3-pexpect >/dev/null
sudo chmod 666 /dev/kvm
curl -fsSL "$1" -o base.img
qemu-img create -q -f qcow2 -F qcow2 -b base.img disk.qcow2 30G
ssh-keygen -q -t ed25519 -N '' -f key
cat > user-data <<X
#cloud-config
hostname: muse
users:
  - name: ann
    groups: sudo
    shell: /bin/bash
    lock_passwd: false
    plain_text_passwd: home-pass-1
    ssh_authorized_keys: ["$(cat key.pub)"]
disable_root: false
runcmd:
  - mkdir -p /root/.ssh && echo "$(cat key.pub)" > /root/.ssh/authorized_keys
X
cloud-localds seed.img user-data
sudo ip link add br0 type bridge
sudo ip addr add 192.168.0.1/24 dev br0
sudo ip link set br0 up
sudo ip tuntap add tap0 mode tap
sudo ip link set tap0 master br0 up
sudo sysctl -qw net.ipv4.ip_forward=1
sudo iptables -t nat -A POSTROUTING -s 192.168.0.0/24 ! -d 192.168.0.0/24 -j MASQUERADE
sudo iptables -I FORWARD -i br0 -j ACCEPT; sudo iptables -I FORWARD -o br0 -j ACCEPT
sudo dnsmasq --interface=br0 --bind-interfaces --dhcp-range=192.168.0.10,192.168.0.10,12h --server=1.1.1.1 --no-resolv
sudo qemu-system-x86_64 -enable-kvm -cpu host -smp 2 -m 4096 -display none -daemonize \
  -drive file=disk.qcow2,if=virtio,discard=unmap -drive file=seed.img,if=virtio,format=raw \
  -netdev tap,id=n,ifname=tap0,script=no,downscript=no -device virtio-net-pci,netdev=n -serial file:serial.log
# The NAS
mkdir -p nas/photos nas/backup; chmod -R 777 nas
docker run -d --name nas -p 192.168.0.1:445:445 -v ~/trial/nas:/nas -e 'ACCOUNT_family=nas-pass-1' \
  -e 'SAMBA_VOLUME_CONFIG_photos=[photos]; path=/nas/photos; valid users = family; read only = no; browseable = yes' \
  -e 'SAMBA_VOLUME_CONFIG_backup=[backup]; path=/nas/backup; valid users = family; read only = no; browseable = yes' \
  ghcr.io/servercontainers/samba:latest >/dev/null || echo NAS FAILED
for i in $(seq 90); do ssh -i key -o StrictHostKeyChecking=no -o ConnectTimeout=3 ann@192.168.0.10 true 2>/dev/null && break; sleep 2; done
ssh -i key ann@192.168.0.10 'cloud-init status --wait; cat /etc/os-release | head -2; free -m; df -h /; command -v curl docker age || true'
cd ~/trial && npm init -y >/dev/null && npm i --silent playwright >/dev/null
