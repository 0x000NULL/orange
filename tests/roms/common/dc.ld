/* Orange's test programs (MIT): the boot file is loaded and entered at 8C010000h. */
OUTPUT_FORMAT("elf32-sh-linux")
OUTPUT_ARCH(sh)
ENTRY(_start)

SECTIONS
{
	. = 0x8C010000;
	.text : { *(.text.start) *(.text .text.*) }
	.rodata : { *(.rodata .rodata.*) }
	.data : { *(.data .data.*) }
	. = ALIGN(4);
	__bss_start = .;
	.bss : { *(.bss .bss.*) *(COMMON) }
	. = ALIGN(4);
	__bss_end = .;
	/DISCARD/ : { *(.comment) *(.note*) *(.eh_frame*) *(.gnu*) }
}
