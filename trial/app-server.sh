#!/usr/bin/env bash
# The server of the other trial, awake again at the same address on this Mac or PC.
set -uxo pipefail
work=$1; cd "$work"; chmod 600 key
run=$(gh api "repos/$GITHUB_REPOSITORY/actions/artifacts?name=trial-server&per_page=1" --jq '.artifacts[0].workflow_run.id'); echo "server of $run"
case $(uname -s) in
  Darwin) sudo ifconfig lo0 alias 192.168.0.10/32; q=qemu-system-x86_64; speed='-accel tcg,thread=multi,tb-size=1024 -cpu max' ;;
  *) netsh interface ipv4 add address "Loopback Pseudo-Interface 1" 192.168.0.10 255.255.255.255; q='/c/Program Files/qemu/qemu-system-x86_64.exe'; speed='-accel whpx,kernel-irqchip=off -accel tcg,thread=multi -cpu qemu64' ;;
esac
nohup "$q" -machine q35 $speed -smp 3 -m 3072 -display none -serial file:serial.log \
  -drive file=server.qcow2,if=virtio -device virtio-net-pci,netdev=n,mac=52:54:00:12:34:56 \
  -netdev user,id=n,net=192.168.0.0/24,host=192.168.0.2,dns=192.168.0.3,dhcpstart=192.168.0.10,hostfwd=tcp:192.168.0.10:8081-192.168.0.10:8081,hostfwd=tcp:127.0.0.1:2222-192.168.0.10:22 > qemu.log 2>&1 &
for i in $(seq 90); do curl -fsS -m 5 http://192.168.0.10:8081/healthz && echo "SERVER AWAKE after $((i*8))s" && exit 0; sleep 8; done
tail -5 qemu.log; tail -c 2000 serial.log; exit 1
