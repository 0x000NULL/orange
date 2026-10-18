/* Orange's test runtime (MIT). */
#include "ort.h"

#define SCSCR2 (*(volatile u16 *)0xFFE80008)
#define SCFTDR2 (*(volatile u8 *)0xFFE8000C)
#define SCFSR2 (*(volatile u16 *)0xFFE80010)
#define SCFSR2_TDFE 0x0020
#define SCSCR2_TE 0x0020

void ort_init(void)
{
	SCSCR2 = SCSCR2_TE;
}

void ort_putc(char c)
{
	while (!(SCFSR2 & SCFSR2_TDFE))
		;
	SCFTDR2 = (u8)c;
	/* TDFE and TEND clear by writing 0 after reading 1 (manual 16.2.7). */
	SCFSR2 = SCFSR2 & ~0x0060;
}

void ort_puts(const char *s)
{
	while (*s)
		ort_putc(*s++);
}

void ort_puthex(u32 v)
{
	for (int i = 28; i >= 0; i -= 4)
		ort_putc("0123456789abcdef"[(v >> i) & 15]);
}

void ort_mailbox_start(void)
{
	ORT_MAILBOX[1] = 0;
	ORT_MAILBOX[2] = ORT_RUNNING;
	ORT_MAILBOX[3] = 0;
	ORT_MAILBOX[0] = ORT_MAGIC;
}

void ort_heartbeat(void)
{
	ORT_MAILBOX[1]++;
}

void ort_status(u32 status, u32 failures)
{
	ORT_MAILBOX[3] = failures;
	ORT_MAILBOX[2] = status;
}
