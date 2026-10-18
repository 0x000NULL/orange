/* hello (MIT): Orange's first program and the apps' golden. It says hello over the SCIF, then
   spins in its main loop, beating the mailbox's heartbeat. */
#include "ort.h"

int main(void)
{
	ort_init();
	ort_puts("Orange hello: main loop reached\n");
	ort_mailbox_start();
	ort_status(ORT_PASS, 0);
	for (;;)
		ort_heartbeat();
}
