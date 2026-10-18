/* Orange's test runtime (MIT): text out over the SCIF (SH7750 hardware manual section 16) and the
   mailbox the harness reads (orange-core MAILBOX). */
#ifndef ORT_H
#define ORT_H

typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;

#define ORT_MAILBOX ((volatile u32 *)0x8CFF0000)
#define ORT_MAGIC 0x5954544Fu /* "OTTY" */
#define ORT_RUNNING 0
#define ORT_PASS 1
#define ORT_FAIL 2

void ort_init(void);
void ort_putc(char c);
void ort_puts(const char *s);
void ort_puthex(u32 v);
/* Mailbox: magic, heartbeat (+4), status (+8), failures (+12). */
void ort_mailbox_start(void);
void ort_heartbeat(void);
void ort_status(u32 status, u32 failures);

/* GCC's -m4 code keeps FPSCR.PR = 1 between statements and flips it with XOR, so single-precision
   asm (FIPR, FTRV, FLDI1, FSQRT on FRn) must set PR = 0 itself and restore FPSCR before it ends.
   Wrap the whole asm body: ORT_SINGLE_BEGIN body ORT_SINGLE_END, clobbering ORT_SINGLE_CLOBBERS. */
#define ORT_SINGLE_BEGIN                                                                           \
	"sts fpscr, r7\n\tmov.l 9f, r6\n\tand r7, r6\n\tlds r6, fpscr\n\tbra 8f\n\tnop\n\t"            \
	".balign 4\n9: .long 0xFFF7FFFF\n8:\n\t"
#define ORT_SINGLE_END "\n\tlds r7, fpscr"
#define ORT_SINGLE_CLOBBERS "r6", "r7"

#endif
