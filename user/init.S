.global _start
.text
_start:
    # int 0x80 syscall 1
    # write to terminal
    mov $1, %rax
    int $0x80

    # sys_exit
    mov $2, %rax
    int $0x80

.loop:
    jmp .loop
