.section .multiboot_header, "aw"
.align 8
header_start:
    .long 0xe85250d6          /* magic number (multiboot 2) */
    .long 0                   /* architecture 0 (protected mode i386) */
    .long header_end - header_start /* header length */
    .long 0x100000000 - (0xe85250d6 + 0 + (header_end - header_start)) /* checksum */

    /* optional multiboot tags here */
    .align 8
framebuffer_tag_start:
    .short 5 /* tag type: framebuffer */
    .short 0 /* flags: optional */
    .long framebuffer_tag_end - framebuffer_tag_start
    .long 800 /* width */
    .long 600 /* height */
    .long 32  /* depth (bits per pixel) */
framebuffer_tag_end:
    .align 8

    /* end tag */
    .short 0
    .short 0
    .long 8
header_end:

.section .bss
.align 4096
p4_table:
    .skip 4096
p3_table:
    .skip 4096
p2_table:
    .skip 4096
stack_bottom:
    .skip 262144 # 256KB for huge Rust structures
stack_top:

.section .rodata
gdt64:
    .quad 0 # zero entry
    .quad (1<<43) | (1<<44) | (1<<47) | (1<<53) # code segment
.align 4
    .word 0
gdt64_pointer:
    .word gdt64_pointer - gdt64 - 1
    .quad gdt64

.section .text
.global start
.code32
start:
    /* Set up stack */
    mov $stack_top, %esp

    /* Push Magic and Info */
    push %ebx
    push %eax

    /* Setup crude Page Tables for Long Mode */
    /* Map first P4 entry to P3 table */
    mov $p3_table, %eax
    or $0b11, %eax # present + writable
    mov %eax, p4_table

    /* Map first P3 entry to P2 table */
    mov $p2_table, %eax
    or $0b11, %eax
    mov %eax, p3_table

    /* Map each P2 entry to a huge 2MiB page */
    mov $0, %ecx # counter
map_p2_table:
    /* map ecx-th P2 entry to a huge page that starts at address 2MiB*ecx */
    mov $0x200000, %eax
    mul %ecx 
    or $0b10000011, %eax # present + writable + huge
    mov %eax, p2_table(,%ecx,8)

    inc %ecx
    cmp $512, %ecx
    jne map_p2_table

    /* Enable PAE (Physical Address Extension) */
    mov %cr4, %eax
    or $(1 << 5), %eax
    mov %eax, %cr4

    /* Set the long mode bit in the EFER MSR (model specific register) */
    mov $0xC0000080, %ecx
    rdmsr
    or $(1 << 8), %eax
    wrmsr

    /* Load P4 to CR3 register (cpu uses this to access the P4 table) */
    mov $p4_table, %eax
    mov %eax, %cr3

    /* Enable paging */
    mov %cr0, %eax
    or $(1 << 31), %eax
    mov %eax, %cr0

    /* Load the 64-bit GDT */
    lgdt gdt64_pointer

    /* Far jump to long mode */
    ljmp $8, $long_mode_start

.code64
long_mode_start:
    /* reload data segment registers */
    mov $0, %ax
    mov %ax, %ss
    mov %ax, %ds
    mov %ax, %es
    mov %ax, %fs
    mov %ax, %gs

    /* Enable SSE instructions (CR0 & CR4) */
    mov %cr0, %rax
    and $0xFFFB, %ax      # Clear CR0.EM (bit 2)
    or $0x2, %ax          # Set CR0.MP (bit 1)
    mov %rax, %cr0

    mov %cr4, %rax
    or $(3 << 9), %ax     # Set CR4.OSFXSR (bit 9) and CR4.OSXMMEXCPT (bit 10)
    mov %rax, %cr4

    /* Pop the Multiboot parameters previously pushed as two 32-bit values */
    pop %rax
    mov %eax, %edi       # eax was pushed last (Multiboot magic)
    shr $32, %rax
    mov %eax, %esi       # ebx was pushed first (Multiboot info pointer)

    call kernel_main

1:  hlt
    jmp 1b

