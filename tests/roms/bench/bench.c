/* bench (MIT): a steady mix of what games do, for speed numbers (PROGRESS "Speed"). Each round
   transforms 256 vertices with FTRV, sums a 4 KB table with integer arithmetic and branches, and
   copies 1 KB; then it beats the mailbox's heartbeat. It never ends. */
#include "ort.h"

static float verts[256][4];
static float out[256][4];
static u32 table[1024];
static u32 dst[256];

static void load_matrix(void)
{
	/* XMTRX = a scaled rotation-ish matrix (any finite values do) */
	static const float m[16] = { 0.5f, 0.25f, 0, 0, -0.25f, 0.5f, 0, 0, 0, 0, 1, 0, 2, 3, 4, 1 };
	const float *p = m;
	__asm__ volatile(
		ORT_SINGLE_BEGIN
		"frchg\n\t"
		"fmov.s @%0+, fr0\n\tfmov.s @%0+, fr1\n\tfmov.s @%0+, fr2\n\tfmov.s @%0+, fr3\n\t"
		"fmov.s @%0+, fr4\n\tfmov.s @%0+, fr5\n\tfmov.s @%0+, fr6\n\tfmov.s @%0+, fr7\n\t"
		"fmov.s @%0+, fr8\n\tfmov.s @%0+, fr9\n\tfmov.s @%0+, fr10\n\tfmov.s @%0+, fr11\n\t"
		"fmov.s @%0+, fr12\n\tfmov.s @%0+, fr13\n\tfmov.s @%0+, fr14\n\tfmov.s @%0+, fr15\n\t"
		"frchg"
		ORT_SINGLE_END
		: "+r"(p)
		:
		: "memory", ORT_SINGLE_CLOBBERS);
}

static void transform(void)
{
	for (int i = 0; i < 256; i++) {
		const float *s = verts[i];
		float *d = out[i] + 4;
		__asm__ volatile(
			ORT_SINGLE_BEGIN
			"fmov.s @%0+, fr0\n\tfmov.s @%0+, fr1\n\tfmov.s @%0+, fr2\n\tfmov.s @%0+, fr3\n\t"
			"ftrv xmtrx, fv0\n\t"
			"fmov.s fr3, @-%1\n\tfmov.s fr2, @-%1\n\tfmov.s fr1, @-%1\n\tfmov.s fr0, @-%1"
			ORT_SINGLE_END
			: "+r"(s), "+r"(d)
			:
			: "fr0", "fr1", "fr2", "fr3", "memory", ORT_SINGLE_CLOBBERS);
	}
}

static u32 checksum(void)
{
	u32 sum = 0;
	for (int i = 0; i < 1024; i++) {
		u32 v = table[i];
		if (v & 1)
			sum += v >> 1;
		else
			sum ^= v << 3;
	}
	return sum;
}

int main(void)
{
	ort_init();
	ort_mailbox_start();
	ort_puts("bench\n");
	for (int i = 0; i < 256; i++)
		for (int j = 0; j < 4; j++)
			verts[i][j] = (float)(i + j);
	for (int i = 0; i < 1024; i++)
		table[i] = i * 2654435761u;
	load_matrix();
	u32 sum = 0;
	for (;;) {
		transform();
		sum += checksum();
		for (int i = 0; i < 256; i++)
			dst[i] = table[i] + sum;
		ort_heartbeat();
	}
}
