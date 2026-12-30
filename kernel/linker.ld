/* Links the kernel at KERNEL_BASE from the boot protocol. Each segment starts
   on its own page, so the bootloader can give it its own permissions. */
ENTRY(_start)

PHDRS
{
    text   PT_LOAD FLAGS(5); /* read, execute */
    rodata PT_LOAD FLAGS(4); /* read */
    data   PT_LOAD FLAGS(6); /* read, write */
}

SECTIONS
{
    . = 0xffffffff80000000;
    .text : { *(.text .text.*) } :text

    . = ALIGN(4K);
    .rodata : { *(.rodata .rodata.*) } :rodata

    . = ALIGN(4K);
    .data : { *(.data .data.*) *(.got .got.*) } :data
    .bss : { *(.bss .bss.*) *(COMMON) } :data

    /DISCARD/ : { *(.eh_frame*) *(.comment*) *(.note*) }
}
