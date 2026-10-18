/* Orange's test programs (MIT): the entry at 8C010000h. Sets the stack, clears .bss, calls main.
   Our own runtime: no SDK, no KallistiOS (CLEAN-ROOM). */

	.section .text.start, "ax"
	.global	_start
_start:
	mov.l	stack_k, r15
	mov.l	fpscr_k, r0		/* GCC's -m4 ABI: PR = 1 at every call, round to nearest */
	lds	r0, fpscr
	mov.l	bss_start_k, r0
	mov.l	bss_end_k, r1
	mov	#0, r2
1:	cmp/hs	r1, r0
	bt	2f
	mov.l	r2, @r0
	bra	1b
	add	#4, r0
2:	mov.l	main_k, r0
	jsr	@r0
	nop
3:	bra	3b
	nop

	.align	2
stack_k:	.long	0x8D000000
fpscr_k:	.long	0x00080000
bss_start_k:	.long	__bss_start
bss_end_k:	.long	__bss_end
main_k:		.long	main

	.section .note.GNU-stack, "", %progbits
