/* aicatest (MIT): Orange's own test of its AICA channel model (M5), driven from the SH-4 alone (the
   ARM stays held). Every register meaning used here is one of Orange's hypotheses or provisional
   choices (orange-core aica/channel.rs; CLEAN-ROOM), so this program tests the model
   against itself and makes tones at known pitches for a listener, not against hardware.

   It writes two one-period waves into sound RAM, then plays five tones of about a second each,
   timing each by counting the channel's loop wraps (02810h bit 15, selected through 0280Dh):
     1. PCM16 triangle, 100-sample loop, pitch 0: BASE_RATE / 100 = 441 Hz, centred
     2. the same an octave up (+18h bits 14-11 = 1): 882 Hz
     3. PCM8 square, 100-sample loop, pitch 0: 441 Hz, panned 1Fh
     4. the same panned 0Fh
     5. the triangle at fraction 1024 (+18h bits 10-0): 661.5 Hz, centred
   It checks that the position (02814h) stays inside the loop, says each step over the TTY and
   reports pass or fail in the mailbox. */
#include "ort.h"

#define REG ((volatile u8 *)0xA0700000)
#define ARAM ((volatile u8 *)0xA0800000)
#define WAVE16 0x10000 /* sound RAM offsets */
#define WAVE8 0x11000
#define PERIOD 100

static u32 failures;

static void reg16(u32 o, u16 v)
{
	*(volatile u16 *)(REG + o) = v;
}

static void reg8(u32 o, u8 v)
{
	REG[o] = v;
}

static u32 reg32(u32 o)
{
	return *(volatile u32 *)(REG + o);
}

static void check(int ok, const char *what)
{
	if (!ok) {
		failures++;
		ort_puts("FAIL ");
		ort_puts(what);
		ort_putc('\n');
	}
}

/* Channel c's registers from offset o. */
#define CH(c, o) ((c) * 0x80 + (o))

static void start(u32 c, u32 addr, u32 format, u16 pitch, u8 pan)
{
	reg16(CH(c, 0x00), 0); /* stopped while set up */
	reg16(CH(c, 0x04), addr & 0xFFFF);
	reg16(CH(c, 0x08), 0);
	reg16(CH(c, 0x0C), PERIOD);
	reg16(CH(c, 0x18), pitch);
	reg8(CH(c, 0x24), pan);
	reg8(CH(c, 0x25), 0x0F);
	reg8(CH(c, 0x29), 0);
	reg16(CH(c, 0x00), 0x4000 | format << 7 | (addr >> 16 & 0x7F));
}

static void stop(u32 c)
{
	reg16(CH(c, 0x00), 0);
}

/* Waits for `wraps` loop wraps of channel c, checking the position on the way. */
static void play(u32 c, u32 wraps, const char *what)
{
	u32 seen = 0, polls = 0, outside = 0;
	reg8(0x280D, c);
	(void)reg32(0x2810); /* clear a stale wrap */
	while (seen < wraps && polls < 50000000) {
		if (reg32(0x2810) & 0x8000)
			seen++;
		if (reg32(0x2814) >= PERIOD)
			outside++;
		polls++;
		ort_heartbeat();
	}
	ort_puts(what);
	ort_puts(": wraps ");
	ort_puthex(seen);
	ort_putc('\n');
	check(seen == wraps, "the loop wrapped as often as asked");
	check(outside == 0, "the position stayed inside the loop");
}

int main(void)
{
	ort_init();
	ort_puts("Orange aicatest\n");
	ort_mailbox_start();

	/* one period each: a triangle (PCM16, peak 12000) and a square (PCM8, +-48) */
	for (u32 i = 0; i < PERIOD; i++) {
		int t = i < PERIOD / 2 ? (int)i : (int)(PERIOD - i);
		short s16 = (short)((t * 4 - PERIOD) * 12000 / PERIOD);
		*(volatile u16 *)(ARAM + WAVE16 + 2 * i) = (u16)s16;
		ARAM[WAVE8 + i] = (u8)(i < PERIOD / 2 ? 48 : -48);
	}

	start(0, WAVE16, 0, 0x0000, 0x00);
	play(0, 441, "pcm16 441 Hz centre");
	start(0, WAVE16, 0, 1 << 11, 0x00);
	play(0, 882, "pcm16 882 Hz centre");
	stop(0);
	start(1, WAVE8, 1, 0x0000, 0x1F);
	play(1, 441, "pcm8 441 Hz pan 1F");
	start(1, WAVE8, 1, 0x0000, 0x0F);
	play(1, 441, "pcm8 441 Hz pan 0F");
	stop(1);
	start(0, WAVE16, 0, 1024, 0x00);
	play(0, 662, "pcm16 661.5 Hz centre");
	stop(0);

	ort_puts(failures ? "aicatest: FAIL\n" : "aicatest: PASS\n");
	ort_status(failures ? ORT_FAIL : ORT_PASS, failures);
	for (;;)
		ort_heartbeat();
}
