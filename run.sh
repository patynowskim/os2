#!/bin/bash
set -e

echo "Building Kernel..."
cargo build --target x86_64-os.json -Z build-std=core,alloc,compiler_builtins -Zjson-target-spec

echo "Preparing ISO directory..."
mkdir -p build/isodir/boot/grub
cp target/x86_64-os/debug/kernel build/isodir/boot/kernel.bin

cat > build/isodir/boot/grub/grub.cfg << EOF
set timeout=0
set default=0

menuentry "OS2 Microkernel" {
    multiboot2 /boot/kernel.bin
    boot
}
EOF

echo "Generating ISO..."
if ! dpkg -l | grep -q "grub-pc-bin"; then
    echo "WARNING: grub-pc-bin is not installed! grub-mkrescue will generate an unbootable ISO."
    echo "Please run: sudo apt-get update && sudo apt-get install -y grub-pc-bin mtools xorriso"
fi
grub-mkrescue -o build/os2.iso build/isodir

echo "Booting OS2 in QEMU..."
# Using -display none for WSL environments to route output purely directly to stdio.
# Change to -vga std if you want to see the grub screen/future framebuffer.
qemu-system-x86_64 \
    -cdrom build/os2.iso \
    -serial stdio \
    -d in_asm,int -D qemu.log # To debug if it crashes on boot
