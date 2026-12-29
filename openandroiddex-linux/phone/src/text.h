/* text.h: what can be said about words and numbers without a phone: how many texts they will be
 * sent as, whether something typed is a number, how one is written for reading, and whether a
 * text has a code in it. (ph_text_count and ph_is_number are in phone.h.)
 */
#ifndef OADX_TEXT_H
#define OADX_TEXT_H

#include <glib.h>

G_BEGIN_DECLS

/* The code in a text somebody is meant to type in somewhere ("493021"), or NULL. */
char *text_code (const char *text);

/* One line, without the breaks and the blanks at its ends; at most so many characters. */
char *text_one_line (const char *text, int most);

/* A number in the one form that can be compared: "+31612345678" when the country is known (from
 * the number itself, or from region, "NL"), a short number or a sender's word as it is. */
char *number_plain (const char *number, const char *region);

/* "+31 6 12345678": only for a number the phone has not written for us itself. */
char *number_spaced (const char *number);

G_END_DECLS

#endif
