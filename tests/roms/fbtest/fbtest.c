/* fbtest (MIT): the apps' golden. A fixed picture written straight into the frame buffer and shown
   through FB_R_CTRL, FB_R_SIZE and FB_R_SOF1 (Comstedt's pvr.html; orange-core pvr scan_out), no
   tile accelerator: 640 x 480, RGB565, progressive. The top half is eight colour bars, the bottom
   half a red/green ramp over a blue checkerboard, so every channel and both axes are exercised. */
#include "ort.h"

#define REG(a) (*(volatile u32 *)(a))
#define FB_R_CTRL 0xA05F8044
#define FB_R_SOF1 0xA05F8050
#define FB_R_SIZE 0xA05F805C
#define VO_CONTROL 0xA05F80D0
/* Video RAM through the 32-bit interface (area 1, address bit 24) */
#define VRAM32 ((volatile u32 *)0xA5000000)

#define W 640
#define H 480

static u32 rgb565(u32 r, u32 g, u32 b)
{
	return (r >> 3) << 11 | (g >> 2) << 5 | (b >> 3);
}

static u32 pixel(u32 x, u32 y)
{
	static const u32 bars[8][3] = {
		{255, 255, 255}, {255, 255, 0}, {0, 255, 255}, {0, 255, 0},
		{255, 0, 255},   {255, 0, 0},   {0, 0, 255},   {0, 0, 0},
	};
	if (y < H / 2) {
		const u32 *c = bars[x / (W / 8)];
		return rgb565(c[0], c[1], c[2]);
	}
	u32 r = x * 255 / (W - 1);
	u32 g = (y - H / 2) * 255 / (H / 2 - 1);
	u32 b = ((x / 16) ^ (y / 16)) & 1 ? 255 : 0;
	return rgb565(r, g, b);
}

int main(void)
{
	ort_init();
	/* two pixels per 32-bit word, the left one in the low half (little-endian) */
	for (u32 y = 0; y < H; y++)
		for (u32 x = 0; x < W; x += 2)
			VRAM32[(y * W + x) / 2] = pixel(x, y) | pixel(x + 1, y) << 16;
	REG(VO_CONTROL) = 0;                 /* progressive: one field, SOF1 */
	REG(FB_R_SOF1) = 0;
	/* modulo 1 (rows follow each other), H lines, W * 2 / 4 words per line, each field less one */
	REG(FB_R_SIZE) = 1u << 20 | (H - 1) << 10 | (W * 2 / 4 - 1);
	REG(FB_R_CTRL) = 1u << 2 | 1;        /* COL 1 = RGB565, DE = 1 */
	ort_puts("Orange fbtest: picture written\n");
	ort_mailbox_start();
	ort_status(ORT_PASS, 0);
	for (;;)
		ort_heartbeat();
}
