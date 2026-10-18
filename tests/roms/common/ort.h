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

#endif
