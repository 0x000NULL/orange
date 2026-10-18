/* cputest (MIT): exception and interrupt handlers at VBR + 100h, 400h, 600h (SH-4 software manual
   section 5). They run on bank 1 with BL set, so R0-R7 are free. Each records what happened in
   ort_exc (code), ort_exc_count, and returns. */

	.section .text.vectors, "ax"
	.balign	1024
	.global	vbr_base
vbr_base:
	.org	0x100
general:
	mov.l	expevt_k, r0
	mov.l	@r0, r1			/* r1 = EXPEVT */
	mov.l	exc_k, r2
	mov.l	r1, @r2
	mov.l	tra_k, r0
	mov.l	@r0, r3
	mov.l	tra_seen_k, r2
	mov.l	r3, @r2
	mov.l	count_k, r2
	mov.l	@r2, r3
	add	#1, r3
	mov.l	r3, @r2
	mov.w	code_trapa, r4
	cmp/eq	r1, r4
	bt	1f			/* TRAPA: SPC is already the next instruction */
	stc	spc, r5			/* anything else: skip the faulting instruction */
	add	#2, r5
	ldc	r5, spc
1:	stc	ssr, r5			/* clear FD in the saved SR (the FPU-disable test) */
	mov.l	fd_k, r6
	not	r6, r6
	and	r6, r5
	ldc	r5, ssr
	rte
	nop
	.balign	4
expevt_k:	.long	0xFF000024
tra_k:		.long	0xFF000020
exc_k:		.long	ort_exc
tra_seen_k:	.long	ort_tra
count_k:	.long	ort_exc_count
fd_k:		.long	0x00008000
code_trapa:	.word	0x160

	.org	0x400
tlbmiss:
	mov.l	expevt_k2, r0
	mov.l	@r0, r1
	mov.l	exc_k2, r2
	mov.l	r1, @r2
	mov.l	miss_count_k, r2
	mov.l	@r2, r3
	add	#1, r3
	mov.l	r3, @r2
	mov.l	ptel_k, r0		/* PTEL = the entry the test prepared; PTEH holds the VPN */
	mov.l	@r0, r1
	mov.l	ptel_reg_k, r2
	mov.l	r1, @r2
	ldtlb
	nop
	rte				/* retry the access */
	nop
	.balign	4
expevt_k2:	.long	0xFF000024
exc_k2:		.long	ort_exc
miss_count_k:	.long	ort_miss_count
ptel_k:		.long	ort_pending_ptel
ptel_reg_k:	.long	0xFF000004

	.org	0x600
irq:
	mov.l	intevt_k, r0
	mov.l	@r0, r1
	mov.l	irq_code_k, r2
	mov.l	r1, @r2
	mov.l	irq_count_k, r2
	mov.l	@r2, r3
	add	#1, r3
	mov.l	r3, @r2
	mov	#0, r4			/* stop TMU0 (TSTR = 0) and clear its UNF (TCR0 = 0) */
	mov.l	tstr_k, r0
	mov.b	r4, @r0
	mov.l	tcr0_k, r0
	mov.w	r4, @r0
	rte
	nop
	.balign	4
intevt_k:	.long	0xFF000028
irq_code_k:	.long	ort_irq_code
irq_count_k:	.long	ort_irq_count
tstr_k:		.long	0xFFD80004
tcr0_k:		.long	0xFFD80010

	.section .note.GNU-stack, "", %progbits
