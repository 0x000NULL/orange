/* cputest (MIT): Orange's M1 self-checking CPU test. Each check prints "ok <name>" or
   "FAIL <name> <got> <want>" over the SCIF; the mailbox ends with PASS or FAIL and the number of
   failures. Covers the integer unit, the FPU (single, double, pair moves, FIPR, FTRV), exceptions
   (TRAPA, address error, FPU disable), the MMU (a mapping and a TLB-miss refill), the store queues,
   the operand cache's RAM mode, a TMU interrupt and a DMAC transfer. */
#include "ort.h"

extern char vbr_base[];

volatile u32 ort_exc, ort_tra, ort_exc_count, ort_miss_count, ort_pending_ptel;
volatile u32 ort_irq_code, ort_irq_count;

/* volatile: Debian's GCC 12 (-O2) branched on a T bit computed before intervening calls when this
   was a plain static (the PASS/FAIL line disagreed with the mailbox); see also the TMU spin loop */
static volatile u32 failures;

#define REG32(a) (*(volatile u32 *)(a))
#define REG16(a) (*(volatile u16 *)(a))
#define REG8(a) (*(volatile u8 *)(a))

static void check(const char *name, u32 got, u32 want)
{
	if (got == want) {
		ort_puts("ok ");
		ort_puts(name);
		ort_putc('\n');
	} else {
		failures++;
		ort_puts("FAIL ");
		ort_puts(name);
		ort_putc(' ');
		ort_puthex(got);
		ort_putc(' ');
		ort_puthex(want);
		ort_putc('\n');
	}
	ort_heartbeat();
}

static u32 fbits(float f)
{
	union { float f; u32 u; } x = { f };
	return x.u;
}

static void test_integer(void)
{
	volatile u32 a = 1000, b = 7;
	check("udiv", a / b, 142);
	check("umod", a % b, 6);
	volatile int c = -1000, d = 7;
	check("sdiv", (u32)(c / d), (u32)-142);
	volatile unsigned long long x = 0x123456789ull, y = 0x10001ull;
	check("mul64", (u32)((x * y) >> 32), 0x12346);
	u32 r;
	__asm__ volatile("mov #-4, r1\n\tmov %1, %0\n\tshad r1, %0" : "=&r"(r) : "r"(0x80000000u) : "r1");
	check("shad", r, 0xF8000000);
	__asm__ volatile("swap.w %1, %0" : "=r"(r) : "r"(0x12345678u));
	check("swap.w", r, 0x56781234);
}

static void test_fpu(void)
{
	volatile float a = 1.0f, b = 3.0f;
	check("fdiv.s", fbits(a / b), 0x3EAAAAAB);
	volatile double da = 1.0, db = 3.0;
	union { double d; u32 u[2]; } q = { da / db };
	check("fdiv.d hi", q.u[1], 0x3FD55555);
	check("fdiv.d lo", q.u[0], 0x55555555);
	static const float two = 2.0f, big = 3.0e9f;
	u32 s;
	__asm__ volatile(ORT_SINGLE_BEGIN "fmov.s @%1, fr0\n\tfsqrt fr0\n\tflds fr0, fpul\n\tsts fpul, %0" ORT_SINGLE_END
			 : "=r"(s)
			 : "r"(&two)
			 : "fr0", ORT_SINGLE_CLOBBERS);
	check("fsqrt", s, 0x3FB504F3);
	int t;
	__asm__ volatile(ORT_SINGLE_BEGIN "fmov.s @%1, fr0\n\tftrc fr0, fpul\n\tsts fpul, %0" ORT_SINGLE_END
			 : "=r"(t)
			 : "r"(&big)
			 : "fr0", ORT_SINGLE_CLOBBERS);
	check("ftrc saturates", (u32)t, 0x7FFFFFFF);
	/* FIPR FV0,FV4: (1,2,3,4).(5,6,7,8) = 70 */
	static float v[8] = { 1, 2, 3, 4, 5, 6, 7, 8 };
	float *p = v;
	u32 ip;
	__asm__ volatile(
		ORT_SINGLE_BEGIN
		"fmov.s @%1+, fr0\n\tfmov.s @%1+, fr1\n\tfmov.s @%1+, fr2\n\tfmov.s @%1+, fr3\n\t"
		"fmov.s @%1+, fr4\n\tfmov.s @%1+, fr5\n\tfmov.s @%1+, fr6\n\tfmov.s @%1+, fr7\n\t"
		"fipr fv0, fv4\n\tflds fr7, fpul\n\tsts fpul, %0"
		ORT_SINGLE_END
		: "=&r"(ip), "+r"(p)
		:
		: "fr0", "fr1", "fr2", "fr3", "fr4", "fr5", "fr6", "fr7", ORT_SINGLE_CLOBBERS);
	check("fipr", ip, fbits(70.0f));
	/* FTRV with XMTRX = 2 * identity doubles FV0 = (1,2,3,4); 8 = FV0[3] after */
	u32 tv;
	__asm__ volatile(
		ORT_SINGLE_BEGIN
		"frchg\n\t"
		"fldi1 fr0\n\tfadd fr0, fr0\n\tfldi0 fr1\n\tfldi0 fr2\n\tfldi0 fr3\n\t"
		"fldi0 fr4\n\tfmov fr0, fr5\n\tfldi0 fr6\n\tfldi0 fr7\n\t"
		"fldi0 fr8\n\tfldi0 fr9\n\tfmov fr0, fr10\n\tfldi0 fr11\n\t"
		"fldi0 fr12\n\tfldi0 fr13\n\tfldi0 fr14\n\tfmov fr0, fr15\n\t"
		"frchg\n\t"
		"fldi1 fr0\n\tfadd fr0, fr0\n\tfldi1 fr1\n\tfadd fr1, fr0\n\tfldi0 fr2\n\t" /* fr0 = 3, fr2 = 0 */
		"fldi1 fr3\n\tfadd fr3, fr3\n\tfadd fr3, fr3\n\t"             /* fr3 = 4 */
		"ftrv xmtrx, fv0\n\tflds fr3, fpul\n\tsts fpul, %0"
		ORT_SINGLE_END
		: "=&r"(tv)
		:
		: "fr0", "fr1", "fr2", "fr3", "fr4", "fr5", "fr6", "fr7", "fr8", "fr9", "fr10", "fr11",
		  "fr12", "fr13", "fr14", "fr15", ORT_SINGLE_CLOBBERS);
	check("ftrv", tv, fbits(8.0f));
	/* FSCHG pair store: FR2 goes to the lower address */
	static u32 pair[2];
	__asm__ volatile(
		ORT_SINGLE_BEGIN "fldi1 fr2\n\tfldi0 fr3\n\tfschg\n\tfmov dr2, @%0" ORT_SINGLE_END
		:
		: "r"(pair)
		: "fr2", "fr3", "memory", ORT_SINGLE_CLOBBERS);
	check("fmov pair order", pair[0], 0x3F800000);
}

static void test_exceptions(void)
{
	ort_exc_count = 0;
	__asm__ volatile("trapa #0x20");
	check("trapa expevt", ort_exc, 0x160);
	check("trapa tra", ort_tra, 0x80);
	/* a longword load from a 2-aligned address (asm: GCC splits a C access into two MOV.W) */
	u32 junk;
	__asm__ volatile("mov.l @%1, %0" : "=r"(junk) : "r"(0x8C200002u));
	(void)junk;
	check("address error", ort_exc, 0x0E0);
	/* FPU disable: SR.FD set, an FPU instruction raises 800h (the handler clears FD in SSR) */
	__asm__ volatile(
		"stc sr, r0\n\tmov.l 1f, r1\n\tor r1, r0\n\tldc r0, sr\n\tfldi1 fr0\n\tbra 2f\n\tnop\n\t"
		".balign 4\n1: .long 0x00008000\n2:"
		:
		:
		: "r0", "r1", "fr0");
	check("fpu disable", ort_exc, 0x800);
	check("exception count", ort_exc_count, 3);
}

#define PTEH 0xFF000000
#define PTEL 0xFF000004
#define MMUCR 0xFF000010
#define CCR 0xFF00001C
#define QACR0 0xFF000038

static void test_mmu(void)
{
	/* VA 00400000 -> PA 0C800000 (4 KB, PR = 11, D, V), ASID 1 */
	REG32(PTEH) = 0x00400000 | 1;
	REG32(PTEL) = 0x0C800000 | (1 << 8) | (1 << 4) | (3 << 5) | (1 << 2);
	REG32(MMUCR) = 4; /* TI: invalidate */
	__asm__ volatile("ldtlb\n\tnop");
	REG32(MMUCR) = 1; /* AT */
	REG32(0x00400010) = 0x600DF00D;
	REG32(MMUCR) = 0;
	check("mmu write via va", REG32(0x8C800010), 0x600DF00D);
	/* a miss: the handler loads ort_pending_ptel for VA 00500000 -> PA 0C810000, then retries */
	ort_miss_count = 0;
	ort_pending_ptel = 0x0C810000 | (1 << 8) | (1 << 4) | (3 << 5) | (1 << 2);
	REG32(0x8C810020) = 0x12345678;
	REG32(MMUCR) = 1;
	u32 v = REG32(0x00500020);
	REG32(MMUCR) = 4;
	check("tlb miss refill", v, 0x12345678);
	check("tlb miss count", ort_miss_count, 1);
}

static void test_store_queue(void)
{
	REG32(QACR0) = 3 << 2; /* SQ0 -> area 3 */
	for (u32 i = 0; i < 8; i++)
		REG32(0xE0900000 + 4 * i) = 0xA0 + i;
	__asm__ volatile("pref @%0" : : "r"(0xE0900000u) : "memory");
	check("sq burst first", REG32(0x8C900000), 0xA0);
	check("sq burst last", REG32(0x8C90001C), 0xA7);
}

static void test_ocram(void)
{
	REG32(CCR) = 1 | (1 << 5); /* OCE | ORA */
	REG32(0x7C001000) = 0xC0FFEE00;
	u32 v = REG32(0x7C005000); /* the same RAM area 1 slot, 16 KB on */
	REG32(CCR) = 0;
	check("oc ram", v, 0xC0FFEE00);
}

#define IPRA 0xFFD00004
#define TSTR 0xFFD80004
#define TCOR0 0xFFD80008
#define TCNT0 0xFFD8000C
#define TCR0 0xFFD80010

static void test_tmu_interrupt(void)
{
	ort_irq_count = 0;
	REG16(IPRA) = 5 << 12;
	REG32(TCOR0) = 1000;
	REG32(TCNT0) = 1000;
	REG16(TCR0) = 1 << 5; /* UNIE, P/4 */
	REG8(TSTR) = 1;
	/* the load is asm: GCC 12 compiled a C loop on the volatile without loading it each pass */
	u32 n, spin = 0;
	do
		__asm__ volatile("mov.l @%1, %0" : "=r"(n) : "r"(&ort_irq_count) : "memory");
	while (n == 0 && ++spin < 2000000);
	check("tmu interrupt", ort_irq_count, 1);
	check("tmu intevt", ort_irq_code, 0x400);
}

#define DMAC_SAR1 0xFFA00010
#define DMAC_DAR1 0xFFA00014
#define DMAC_TCR1 0xFFA00018
#define DMAC_CHCR1 0xFFA0001C
#define DMAOR 0xFFA00040

static void test_dmac(void)
{
	for (u32 i = 0; i < 8; i++)
		REG32(0x8CA00000 + 4 * i) = 0xD0 + i;
	REG32(DMAOR) = 1;
	REG32(DMAC_SAR1) = 0x0CA00000;
	REG32(DMAC_DAR1) = 0x0CB00000;
	REG32(DMAC_TCR1) = 8;
	/* DM = SM = increment, RS = auto-request, TS = longword, DE */
	REG32(DMAC_CHCR1) = (1 << 14) | (1 << 12) | (4 << 8) | (3 << 4) | 1;
	for (u32 spin = 0; spin < 100000 && !(REG32(DMAC_CHCR1) & 2); spin++)
		;
	check("dmac te", REG32(DMAC_CHCR1) & 2, 2);
	check("dmac copy", REG32(0x8CB0001C), 0xD7);
	REG32(DMAOR) = 0;
}

/* noipa: the branch on `f` must come from a test inside this function (see `failures`) */
static void __attribute__((noipa)) verdict(u32 f)
{
	ort_puts(f ? "cputest FAIL\n" : "cputest PASS\n");
	ort_status(f ? ORT_FAIL : ORT_PASS, f);
}

int main(void)
{
	ort_init();
	ort_mailbox_start();
	ort_puts("cputest\n");
	/* VBR = our handlers; SR: privileged, bank 0, BL clear, IMASK 0 */
	__asm__ volatile("ldc %0, vbr" : : "r"(vbr_base));
	__asm__ volatile("ldc %0, sr" : : "r"(0x40000000u));
	test_integer();
	test_fpu();
	test_exceptions();
	test_mmu();
	test_store_queue();
	test_ocram();
	test_tmu_interrupt();
	test_dmac();
	verdict(failures);
	for (;;)
		ort_heartbeat();
}
