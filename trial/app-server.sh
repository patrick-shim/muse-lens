#!/usr/bin/env bash
# The server of the other trial, awake again at the same address on this Mac or PC.
set -uxo pipefail
work=$1; cd "$work"; chmod 600 key
case $(uname -s) in
  Darwin) sudo ifconfig lo0 alias 192.168.0.10/32; q=qemu-system-x86_64; speed='-accel tcg,thread=single,tb-size=1024 -cpu max' ;;
  *) netsh interface ipv4 add address "Loopback Pseudo-Interface 1" 192.168.0.10 255.255.255.255; q='/c/Program Files/qemu/qemu-system-x86_64.exe'; speed='-accel tcg,thread=multi -cpu max' ;;
esac
nohup "$q" -machine q35 $speed -smp 3 -m 3072 -display none -serial file:serial.log \
  -drive file=server.qcow2,if=virtio -device virtio-net-pci,netdev=n,mac=52:54:00:12:34:56 \
  -netdev user,id=n,net=192.168.0.0/24,host=192.168.0.2,dns=192.168.0.3,dhcpstart=192.168.0.10,hostfwd=tcp:127.0.0.1:18081-192.168.0.10:8081,hostfwd=tcp:127.0.0.1:2222-192.168.0.10:22 > qemu.log 2>&1 &
nohup node -e "require('net').createServer(a=>{const b=require('net').connect(18081,'127.0.0.1');a.on('error',()=>b.destroy());b.on('error',()=>a.destroy());a.pipe(b).pipe(a)}).listen(8081,'192.168.0.10')" > proxy.log 2>&1 &
set +x
for i in $(seq 100); do curl -sS -m 5 http://192.168.0.10:8081/healthz && echo "SERVER AWAKE after ${SECONDS}s" && exit 0; ((i % 8)) || { echo "-- ${SECONDS}s"; tail -c 400 serial.log; }; sleep 5; done
cat qemu.log proxy.log; tail -c 6000 serial.log; exit 1
