/* stage.h: the two files of oadx-stage, see stage.c. */
#pragma once

#include <stdbool.h>
#include <stdint.h>
#include <xcb/xcb.h>

/* pointer.c: the arrow that is seen wherever no window has a pointer of its own. 0: none could be made. */
xcb_cursor_t stage_pointer (xcb_connection_t *c, const xcb_screen_t *screen);
