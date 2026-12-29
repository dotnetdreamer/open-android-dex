/* text.c: counting texts, and numbers. The codes are in code.c. */
#include "text.h"
#include "phone.h"

#include <string.h>

/* ---- how many texts ----
 *
 * A text has room for 140 bytes. Written in the phone network's own alphabet (GSM 03.38, seven
 * bits a character) that is 160 characters; one single other character, an emoji or a Cyrillic
 * letter, and the whole of it is sent in UTF-16, 70 to a text. In a long one each part gives up
 * six bytes to say which part it is: 153 or 67 are left. */

/* The alphabet beyond ASCII. */
static const gunichar gsm_more[] = {
  0x00A1, 0x00A3, 0x00A4, 0x00A5, 0x00A7, 0x00BF, 0x00C4, 0x00C5, 0x00C6, 0x00C7, 0x00C9, 0x00D1, 0x00D6, 0x00D8,
  0x00DC, 0x00DF, 0x00E0, 0x00E4, 0x00E5, 0x00E6, 0x00E8, 0x00E9, 0x00EC, 0x00F1, 0x00F2, 0x00F6, 0x00F8, 0x00F9,
  0x00FC, 0x0393, 0x0394, 0x0398, 0x039B, 0x039E, 0x03A0, 0x03A3, 0x03A6, 0x03A8, 0x03A9
};

/* How much of a text a character takes in that alphabet: 1; 2 for those that need an escape in
 * front of them; 0 when it is not in it. */
static int gsm_room (gunichar c)
{
  if (c == 0x20AC || (c < 0x80 && c && strchr ("\f^{}\\[~]|", (int) c)))
    return 2;
  if (c == '`')
    return 0;
  if ((c >= 0x20 && c < 0x7F) || c == '\n' || c == '\r')
    return 1;
  for (guint i = 0; i < G_N_ELEMENTS (gsm_more); i++)
    if (gsm_more[i] == c)
      return 1;
  return 0;
}

int ph_text_count (const char *text, int *left)
{
  gboolean gsm = TRUE;
  int total = 0;
  for (const char *p = text; *p && gsm; p = g_utf8_next_char (p)) {
    int n = gsm_room (g_utf8_get_char (p));
    gsm = n > 0;
    total += n;
  }
  if (!gsm) {
    total = 0;
    for (const char *p = text; *p; p = g_utf8_next_char (p))
      total += g_utf8_get_char (p) > 0xFFFF ? 2 : 1;
  }
  const int alone = gsm ? 160 : 70, part = gsm ? 153 : 67;
  if (total <= alone) {
    if (left)
      *left = alone - total;
    return total ? 1 : 0;
  }
  /* Neither an escape and its character nor the two halves of an emoji are torn apart: what does
   * not fit any more goes into the next one as a whole. */
  int texts = 1, used = 0;
  for (const char *p = text; *p; p = g_utf8_next_char (p)) {
    gunichar c = g_utf8_get_char (p);
    int n = gsm ? gsm_room (c) : c > 0xFFFF ? 2 : 1;
    if (used + n > part) {
      texts++;
      used = 0;
    }
    used += n;
  }
  if (left)
    *left = part - used;
  return texts;
}

/* ---- one line ---- */

char *text_one_line (const char *text, int most)
{
  GString *out = g_string_new (NULL);
  gboolean gap = FALSE;
  int n = 0;
  for (const char *p = text ? text : ""; *p; p = g_utf8_next_char (p)) {
    gunichar c = g_utf8_get_char (p);
    if (g_unichar_isspace (c) || c < 0x20) {
      gap = out->len > 0;
      continue;
    }
    if (n >= most) {
      g_string_append (out, "…");
      break;
    }
    if (gap) {
      g_string_append_c (out, ' ');
      n++;
    }
    gap = FALSE;
    g_string_append_unichar (out, c);
    n++;
  }
  return g_string_free (out, FALSE);
}

/* ---- numbers ---- */

gboolean ph_is_number (const char *typed)
{
  int digits = 0;
  for (const char *p = typed ? typed : ""; *p; p = g_utf8_next_char (p)) {
    gunichar c = g_utf8_get_char (p);
    if (g_unichar_digit_value (c) >= 0)
      digits++;
    else if (c == '+' && digits == 0)
      ;
    /* What people and web pages put between the digits. */
    else if (c != ' ' && c != '-' && c != '.' && c != '(' && c != ')' && c != '/' && c != 0xA0 && c != 0x202F &&
             c != 0x2010 && c != 0x2011 && c != 0x2013)
      return FALSE;
  }
  /* From a service's short number to the longest the world's numbering allows, and a little. */
  return digits >= 3 && digits <= 17;
}

/* Which country a number without "+" is from: region and country code, and what stands for "in this
 * country" in front of a number there ("0"), if anything. Only regions where that is simple and
 * sure; for every other one a national number stays as it is, and the phone sorts it out. */
static const struct { char region[3]; char code[4]; char trunk; } countries[] = {
  { "AE", "971", '0' }, { "AT", "43", '0' }, { "AU", "61", '0' }, { "BD", "880", '0' }, { "BE", "32", '0' },
  { "BG", "359", '0' }, { "CH", "41", '0' }, { "CN", "86", '0' }, { "CZ", "420", 0 }, { "DE", "49", '0' },
  { "DK", "45", 0 }, { "EG", "20", '0' }, { "ES", "34", 0 }, { "FI", "358", '0' }, { "FR", "33", '0' },
  { "GB", "44", '0' }, { "GR", "30", 0 }, { "HR", "385", '0' }, { "ID", "62", '0' }, { "IE", "353", '0' },
  { "IL", "972", '0' }, { "IN", "91", '0' }, { "IT", "39", 0 }, { "JP", "81", '0' }, { "KE", "254", '0' },
  { "KR", "82", '0' }, { "LU", "352", 0 }, { "MA", "212", '0' }, { "MY", "60", '0' }, { "NG", "234", '0' },
  { "NL", "31", '0' }, { "NO", "47", 0 }, { "NZ", "64", '0' }, { "PH", "63", '0' }, { "PK", "92", '0' },
  { "PL", "48", 0 }, { "PT", "351", 0 }, { "RO", "40", '0' }, { "RS", "381", '0' }, { "SA", "966", '0' },
  { "SE", "46", '0' }, { "SI", "386", '0' }, { "SK", "421", '0' }, { "TH", "66", '0' }, { "TR", "90", '0' },
  { "UA", "380", '0' }, { "VN", "84", '0' }, { "ZA", "27", '0' },
};

/* Country codes of one and of two digits; all the others have three. */
static int code_length (const char *digits)
{
  static const char two[] = "20 27 30 31 32 33 34 36 39 40 41 43 44 45 46 47 48 49 51 52 53 54 55 56 57 58 60 61 62 63 "
                            "64 65 66 81 82 84 86 90 91 92 93 94 95 98 ";
  if (digits[0] == '1' || digits[0] == '7')
    return 1;
  if (!digits[0] || !digits[1])
    return 0;
  const char key[4] = { digits[0], digits[1], ' ', 0 };
  return strstr (two, key) ? 2 : 3;
}

char *number_plain (const char *number, const char *region)
{
  if (!ph_is_number (number))
    return g_strstrip (g_strdup (number ? number : ""));
  GString *d = g_string_new (NULL);
  for (const char *p = number; *p; p = g_utf8_next_char (p)) {
    int v = g_unichar_digit_value (g_utf8_get_char (p));
    /* "+44 (0)7911 …": that 0 is only for those who dial within the country. */
    if (g_str_has_prefix (p, "(0)") && (*d->str == '+' || g_str_has_prefix (d->str, "00")))
      p += 2;
    else if (v >= 0)
      g_string_append_c (d, '0' + v);
    else if (*p == '+')
      g_string_append_c (d, '+');
  }
  if (d->str[0] == '+')
    return g_string_free (d, FALSE);
  if (g_str_has_prefix (d->str, "00") && d->len > 9) {
    g_string_erase (d, 0, 2);
    g_string_prepend_c (d, '+');
    return g_string_free (d, FALSE);
  }
  /* A short number belongs to no country. */
  if (d->len < 7 || !region)
    return g_string_free (d, FALSE);
  if (strcmp (region, "US") == 0 || strcmp (region, "CA") == 0) {
    if (d->len == 10)
      g_string_prepend (d, "+1");
    else if (d->len == 11 && d->str[0] == '1')
      g_string_prepend_c (d, '+');
    return g_string_free (d, FALSE);
  }
  for (guint i = 0; i < G_N_ELEMENTS (countries); i++) {
    if (strcmp (countries[i].region, region) != 0)
      continue;
    if (countries[i].trunk) {
      if (d->str[0] != countries[i].trunk)
        break;
      g_string_erase (d, 0, 1);
    }
    g_string_prepend (d, countries[i].code);
    g_string_prepend_c (d, '+');
    break;
  }
  return g_string_free (d, FALSE);
}

char *number_spaced (const char *number)
{
  if (!ph_is_number (number))
    return g_strdup (number ? number : "");
  g_autofree char *plain = number_plain (number, NULL);
  const char *p = plain;
  GString *out = g_string_new (NULL);
  if (*p == '+') {
    int n = MIN (1 + code_length (p + 1), (int) strlen (p));
    g_string_append_len (out, p, n);
    p += n;
    if (*p)
      g_string_append_c (out, ' ');
  }
  /* Threes, and what would leave one or two alone goes with the last ones: 612 345 678, 555 012 3456. */
  int left = strlen (p);
  while (left > 0) {
    int n = left <= 4 ? left : 3;
    g_string_append_len (out, p, n);
    p += n;
    left -= n;
    if (left)
      g_string_append_c (out, ' ');
  }
  return g_string_free (out, FALSE);
}
