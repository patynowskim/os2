#!/bin/bash
set -e

echo "Building Kernel..."
~/.cargo/bin/cargo build --target x86_64-os.json -Z build-std=core,alloc,compiler_builtins -Zjson-target-spec

echo "Preparing ISO directory..."
mkdir -p build/isodir/boot/grub
cp target/x86_64-os/debug/kernel build/isodir/boot/kernel.bin

echo "Building Userspace..."
cd user
~/.cargo/bin/cargo build -Z build-std=core,compiler_builtins --target ../x86_64-user.json -Zjson-target-spec
cd ..
cp target/x86_64-user/debug/user build/isodir/boot/initrd.elf

cat > build/isodir/boot/grub/grub.cfg << EOF
set timeout=0
set default=0

menuentry "GFOS2 Microkernel" {
    insmod all_video
    set gfxpayload=keep
    multiboot2 /boot/kernel.bin
    module2 /boot/initrd.elf
    boot
}
EOF

echo "Generating ISO..."
if ! dpkg -l | grep -q "grub-pc-bin"; then
    echo "WARNING: grub-pc-bin is not installed! grub-mkrescue will generate an unbootable ISO."
    echo "Please run: sudo apt-get update && sudo apt-get install -y grub-pc-bin mtools xorriso"
fi
grub-mkrescue -o build/gfos2.iso build/isodir

echo "Booting GFOS2 in QEMU..."
# Using -display none for WSL environments to route output purely directly to stdio.
# Change to -vga std if you want to see the grub screen/future framebuffer.
qemu-system-x86_64 \
    -cdrom build/gfos2.iso \
    -serial stdio
