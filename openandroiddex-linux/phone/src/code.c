/* code.c: is there a code in this text that somebody has to type in somewhere?
 *
 * Banks, shops and Google write them in every language and shape: "Your code is 482913",
 * "G-729104 is your Google verification code", "Uw sms-code: 551 207", "您的验证码是482913，
 * 5分钟内有效". And the same texts are full of numbers that are none: amounts, dates, the last four
 * digits of a card, order numbers, a number to call.
 *
 * So a number is judged by the word it belongs to. Every number in the text takes the nearest
 * word in front of it, in its own sentence, that says what a number is ("code", "order", "card
 * ending in"), and uses it up; when there is none in front, the nearest behind ("… is your code").
 * A thing the code is for ("your code for the room is …") is passed over. What was a code wins, and
 * of several the one closest to its word. Without any word for a code in the text there is no button,
 * and none when in doubt: a wrong one is worse than none.
 */
#include "text.h"

#include <string.h>

/* The words. "*" at an end: the word may go on there ("*code": also "sms-code",
 * "Bestätigungscode"). Written as they are after lower-casing. Where several fit, the longest counts. */

/* A code. */
static const char *const for_code[] = {
  "*code", "*codes", "codenummer", "*kode", "*koden", "kodenya", "*kod", "kodu", "kodunuz*", "kodem", "kodi",
  "*kodo", "*codigo", "*código", "cód.", "*códigos", "*codice", "cod", "codul", "codului", "*koodi", "*koodisi", "*kood", "*kods",
  "*kodas", "*kód", "*kódja", "*kódod", "*kódot", "kóði", "kóðinn", "koda", "kôd", "otp", "*-otp", "otps", "tan", "*-tan", "mtan", "smstan",
  "pin", "*-pin", "pincode", "pin code", "passcode", "*passwort", "*kennwort", "one-time password", "password", "*wachtwoord",
  "contraseña", "clave", "mot de passe", "clé de sécurité", "senha", "hasło", "haslo", "hasłem", "heslo", "lozinka", "geslo", "lösenord",
  "şifre*", "sifre*", "parola*", "jelsz*", "salasana", "sandi", "2fa", "token", "mfa",
  "κωδικ*", "код", "кода", "коду", "кодом", "кодът", "*-код", "пароль", "пароля", "паролем", "парола", "лозинка",
  "*رمز*", "*كود*", "كلمة المرور", "كلمة السر", "الرقم السري", "*کد", "کد*", "*کوڈ*", "קוד", "הקוד", "קודך", "סיסמה", "הסיסמה", "סיסמתך",
  "कोड", "ओटीपी", "पासवर्ड", "કોડ", "ઓટીપી", "কোড", "ওটিপি", "குறியீடு", "కోడ్", "ಕೋಡ್", "*รหัส*", "mã", "mật khẩu", "ma xac", "ma otp", "mat khau",
  "*验证码*", "*驗證碼*", "*校验码*", "*动态码*", "*動態碼*", "*认证码*", "*認證碼*", "*确认码*", "*確認碼*", "*动态密码*", "*動態密碼*",
  "*密码*", "*密碼*", "*激活码*", "*安全码*", "*安全碼*", "*取件码*", "*取件碼*", "*取货码*", "*取貨碼*", "*提货码*", "*口令*",
  "*コード*", "*認証番号*", "*確認番号*", "*暗証番号*", "*パスワード*", "*인증번호*", "*인증코드*", "*확인코드*", "*코드*", "*비밀번호*",
};

/* Something else that has a number of its own, and stands in front of it or behind it. */
static const char *const for_other[] = {
  "order", "orders", "*order number", "bestelling", "*bestelnummer", "*bestellung", "bestellnummer", "*auftrag*", "commande", "pedido",
  "ordine", "zamówieni*", "sipariş*", "заказ*", "طلبك", "*订单*", "*訂單*", "*注文*", "*주문*", "shipment", "*zending*", "*sendung*", "*快递*",
  "ref", "reference", "*referentie*", "référence", "referencia", "referência", "*referenz*", "riferimento", "kenmerk", "invoice", "*factuur*",
  "*rechnung*", "facture", "factura", "fatura", "fattura", "faktura", "booking", "*boeking*", "*buchung*", "*reservation*", "reserva",
  "*reservering*", "flight", "*vlucht*", "flug*", "customer number", "*klantnummer", "*kundennummer", "ticket", "case", "nr", "no",
  "txn", "trx", "transaction", "transactie", "transacción", "transação", "transazione", "transakcj*", "işlem",
  "postcode", "plz", "postleitzahl", "postnummer", "zipcode", "zip-code", "to pincode", "to pin code", "पिन कोड", "પિન કોડ", "barcode",
  "streepjescode", "dresscode", "fehlercode", "foutcode", "felkod", "fejlkode", "feilkode", "klantcode", "clientcode", "relatiecode",
  "debiteurcode", "kundencode", "colour code", "color code", "kleurcode", "farbcode",
};

/* The same, but it has codes too: "Afhaalcode pakket 4829", "code WhatsApp 482-913". */
static const char *const for_thing[] = {
  "parcel", "package", "*pakket", "pakketje", "*pakketnummer", "*paket", "pakete", "*paketnummer", "paketiniz*", "colis", "paquete", "encomenda",
  "pacco", "przesyłk*", "kargo*", "посылк*", "*包裹*", "whatsapp",
};

/* Only in front of it: "card 1234", yet "482913 is the code for your card". */
static const char *const for_other_before[] = {
  "account", "acct", "*rekening*", "*konto*", "compte", "cuenta", "conto", "conta", "card", "*kaart*", "*karte*", "carte", "tarjeta", "cartão",
  "carta", "*kart*", "карт*", "*بطاقة*", "*尾号*", "*尾號*", "ending", "ends", "eindigend*", "eindigt", "endet", "endend*", "terminada", "termina",
  "terminant", "final", "sonu", "оканч*", "ending in", "last four", "id", "user id", "username", "user name", "gebruikersnaam", "benutzername",
  "identifiant", "nom d'utilisateur", "usuario", "usuário", "utilizador", "nome utente", "логин",
  "page", "pagina", "página", "seite", "room", "kamer", "zimmer", "gate", "platform", "train",
};

/* A number to call or to write to. */
static const char *const for_call[] = {
  "call", "tel", "telephone", "phone", "*telefoon*", "*telefon*", "téléphone", "teléfono", "telefono", "bel", "appelez", "llame", "llama",
  "chiama", "ligue", "anrufen", "звоните", "fax",
};

/* Only when the number follows at once: "Client 482913", yet "Dear client, 482913 is your code". */
static const char *const for_whom[] = {
  "customer", "client", "member", "membership", "user", "employee", "klant", "lid", "kunde", "mitglied", "cliente", "utente", "socio", "membre",
};

/* Makes the code in its sentence one for a shop's till, for following a parcel, or for a vote. */
static const char *const for_till[] = {
  "promo*", "*korting*", "*rabat*", "slev*", "coupon*", "*voucher*", "discount*", "descuento", "sconto", "desconto", "réduction", "remise",
  "скидк*", "промокод*", "*优惠*", "*優惠*", "indirim*", "خصم", "*% off", "at checkout", "free delivery", "free shipping",
  "*gutschein*", "cupón", "cupom", "kupon*", "kupong*", "купон*", "قسيمة", "*クーポン*", "*쿠폰*",
  "track", "tracking", "volg", "suivi", "suivez", "suivre", "seguimiento", "rastre*", "tracciamento", "traccia", "отслеж*", "trek",
  "vote", "votez", "vota", "road", "nagar", "marg",
};

/* Makes the "code" beside it something else: "zip code", "code of conduct". */
static const char *const no_code[] = {
  "gift", "gift card", "*cadeau*", "country", "area", "dress", "qr", "qr-code", "source", "referral", "invite", "zip", "postal*", "pocztow*", "posta", "poštov*",
  "البريدي", "fiscal*", "amount", "charges", "sort", "bic", "swift", "branch", "merchant", "store", "product", "item", "of conduct", "review", "word", "words", "name",
  "error", "d'erreur", "de error", "de erro", "di errore", "errore", "błędu", "bledu", "hata", "ошибки", "الخطأ",
};

/* What one does with a code, for texts that never say the word: "Use 0452 to confirm your visit". */
static const char *const to_use[] = {
  "use", "enter", "type", "gebruik", "voer", "vul", "nutzen", "verwenden", "eingeben", "utilisez", "saisissez", "entrez", "usa", "use o",
  "introduce", "introduzca", "ingrese", "ingresa", "inserisci", "digite", "użyj", "wpisz", "kullanın", "girin", "введите", "используйте",
  "أدخل", "استخدم", "*输入*", "*輸入*",
};
static const char *const to_confirm[] = {
  "verify", "verification", "confirm", "confirmation", "log in", "login", "sign in", "activate", "bevestig*", "inloggen", "in te loggen", "verifi*",
  "bestätig*", "anmeld*", "anzumelden", "einloggen", "einzuloggen", "confirmer", "vérifi*", "connecter", "confirmar", "verificar", "iniciar sesión", "conferma*", "verificare", "accedere",
  "autorizz*",
  "potwierdź*", "zalogow*", "doğrula*", "onay*", "подтвер*", "войти", "вход*", "تأكيد", "للتحقق",
};

/* Between a word and its number they say that the two belong together. */
static const char *const that_is[] = {
  "is", "es", "est", "est le", "ist", "lautet", "è", "é", "e", "este", "jest", "je", "er", "är", "ir", "yra", "adalah", "ialah", "là", "la", "είναι",
  "هو", "هي", "הוא", "היא", "है", "છે",
};
/* And these, but only at once: "code nr. 4829". */
static const char *const number_words[] = { "nr", "nr.", "no.", "number", "nummer", "numéro", "número", "numero" };
/* Directly in front of a number they say that it is no code: "… of 4500", "since 2019", "sent to 48291376". */
static const char *const no_code_after[] = {
  "of", "for", "in", "at", "by", "until", "till", "since", "from", "with", "within", "after", "before", "over", "under", "than", "up to",
  "van", "tot", "voor", "op", "om", "sinds", "vanaf", "naar", "met", "na", "binnen", "per", "von", "bis", "für", "fuer", "im", "am", "um", "seit",
  "ab", "an", "nach", "mit", "über", "vor", "de", "du", "à", "au", "en", "dans", "depuis", "avant", "après", "pour", "del", "al", "desde", "hasta",
  "antes", "para", "por", "con", "do", "da", "ao", "até", "com", "di", "dal", "fino", "entro", "til", "till", "för", "från", "fra", "med", "på",
  "od", "z", "za", "po", "dla", "przed", "на", "до", "от", "по", "за", "для", "из", "после", "من", "إلى", "الى", "حتى", "في", "على",
  "*至*", "*到*",
  "the number", "to number", "het nummer", "naar nummer", "die nummer", "le numéro", "au numéro", "el número", "al número", "o número", "il numero",
  "al numero", "na numer", "на номер", "إلى الرقم", "الى الرقم",
};
/* The first word between a code and what it is for: "code for the room". */
static const char *const for_what[] = {
  "for", "to", "of", "voor", "van", "om", "für", "fuer", "zu", "zur", "zum", "von", "pour", "de", "du", "des", "para", "do", "da", "di", "del", "per",
  "dla", "na", "pro", "til", "till", "för", "для", "untuk",
};
static const char *const and_words[] = {
  "and", "en", "und", "et", "y", "ed", "och", "og", "oraz", "и", "ve", "dan", "và", "और",
};

static const char *const money_words[] = {
  "eur", "euro", "euros", "usd", "gbp", "chf", "inr", "rs", "aed", "sar", "egp", "tl", "try", "kr", "sek", "nok", "dkk", "zł", "zl", "pln", "czk", "kč",
  "ft", "huf", "ron", "lei", "руб", "р", "грн", "uah", "jpy", "cny", "rmb", "krw", "brl", "cad", "aud", "nzd", "ringgit", "rm", "php", "thb", "vnd",
  "dollar", "dollars", "pounds", "ريال", "درهم", "جنيه", "元", "円", "원", "块", "บาท",
};
static const char *const unit_words[] = {
  "mb", "gb", "kb", "tb", "km", "kwh", "kg", "min", "mins", "minuten", "minutes", "minutos", "minuti", "sec", "seconds", "uur", "hours", "hrs", "points",
  "punten", "punkte", "puntos", "miles", "steps", "stappen", "m", "m2", "kcal", "мин", "минут", "ميجابايت", "分钟", "分鐘", "分", "年", "月",
};

/* ---- the text, as characters ---- */

#define LONGEST 900

typedef enum { CODE, OTHER, THING, OTHER_BEFORE, CALL, WHOM, TILL, NO_CODE, USE, CONFIRM } Kind;
typedef struct { int from, to; Kind kind; gboolean used; } Label;
/* mixed: letters are in it too. brief: and it is so short that only "code: A7K2" makes it one. loose: written in groups as
 * a number to call is, too. */
typedef struct { int from, to; char *value; gboolean fits, mixed, brief, loose; } Number;

typedef struct {
  gunichar c[LONGEST + 1], low[LONGEST + 1];     /* as written, but digits of any script as 0 to 9; and lower case */
  int      n;
} Text;

static gboolean digit (gunichar c) { return c >= '0' && c <= '9'; }
static gboolean latin (gunichar c) { return c < 0x80 && g_ascii_isalpha ((char) c); }
static gboolean blank (gunichar c) { return c == ' ' || c == 0xA0 || c == 0x202F || c == 0x2009; }
static gboolean dash (gunichar c) { return c == '-' || c == 0x2010 || c == 0x2011 || c == 0x2013; }
static gboolean comma (gunichar c) { return c == ',' || c == 0xFF0C || c == 0x3001 || c == 0x060C; }
static gboolean colon (gunichar c) { return c == ':' || c == 0xFF1A; }

static gboolean in_word (gunichar c) { return g_unichar_isalnum (c) || g_unichar_ismark (c); }

/* A letter that makes one word with the digits beside it ("JD0012"). Not in the scripts that are
 * written without blanks, or hang their endings on a number. */
static gboolean clings (gunichar c)
{
  return c < 0x0530 && (g_unichar_isalpha (c) || c == '_');
}

/* Does the pattern stand at i? Gives its end, or -1. */
static int match (const Text *t, int i, const char *pattern)
{
  if (*pattern == '*')
    pattern++;
  else if (i > 0 && in_word (t->low[i - 1]))
    return -1;
  for (; *pattern && !(*pattern == '*' && !pattern[1]); pattern = g_utf8_next_char (pattern), i++)
    if (i >= t->n || t->low[i] != g_utf8_get_char (pattern))
      return -1;
  if (*pattern != '*' && i < t->n && in_word (t->low[i]))
    return -1;
  return i;
}

static int any (const Text *t, int i, const char *const *words, guint n)
{
  int best = -1;
  for (guint k = 0; k < n; k++)
    best = MAX (best, match (t, i, words[k]));
  return best;
}
#define ANY(t, i, words) any ((t), (i), (words), G_N_ELEMENTS (words))

/* The dot at i ends a short form and no sentence: "p. 3", "Codul dvs. este", "at no. 48". */
static gboolean short_form (const Text *t, int i)
{
  static const char *const before_number[] = { "nr", "no", "num", "núm", "tel", "ref", "apt", "ca", "max", "min" };
  int letters = 0;
  while (letters < 5 && i - letters > 0 && g_unichar_isalpha (t->c[i - letters - 1]))
    letters++;
  if (letters < 2 || i + 2 >= t->n)
    return letters == 1;
  return letters < 5 && (g_unichar_islower (t->c[i + 2]) || (digit (t->c[i + 2]) && ANY (t, i - letters, before_number) == i));
}

/* A sentence, or a line, ends between two places. */
static gboolean broken (const Text *t, int from, int to)
{
  for (int i = from; i < to; i++) {
    gunichar c = t->c[i];
    if (c == '\n' || c == 0x3002 || c == 0xFF01 || c == 0xFF1F || c == 0x0964)
      return TRUE;
    if ((c == '.' || c == '!' || c == '?' || c == 0x061F) && (i + 1 >= t->n || g_unichar_isspace (t->c[i + 1])) &&
        !(c == '.' && short_form (t, i)))
      return TRUE;
  }
  return FALSE;
}

/* Nothing but blanks and signs between two places. */
static gboolean bare (const Text *t, int from, int to)
{
  for (int i = from; i < to; i++)
    if (in_word (t->c[i]))
      return FALSE;
  return TRUE;
}

/* The word that ends at i, blanks behind it left out: is it one of these? */
static gboolean word_before (const Text *t, int i, const char *const *words, guint n)
{
  while (i > 0 && blank (t->c[i - 1]))
    i--;
  int start = i;
  /* Two words at most, and with the apostrophe or the dot that belongs to one. */
  for (int k = 0; k < 2 && start > 0; k++) {
    while (start > 0 && blank (t->c[start - 1]))
      start--;
    while (start > 0 && (in_word (t->c[start - 1]) || t->c[start - 1] == '.' || t->c[start - 1] == '\''))
      start--;
    for (guint w = 0; w < n; w++)
      if (*words[w] != '*' && match (t, start, words[w]) == i)
        return TRUE;
  }
  /* "*到*": in the scripts that are written without blanks. */
  for (guint w = 0; w < n; w++) {
    const int len = *words[w] == '*' ? (int) g_utf8_strlen (words[w], -1) - 2 : 0;
    if (len && i >= len && match (t, i - len, words[w]) == i)
      return TRUE;
  }
  return FALSE;
}
#define WORD_BEFORE(t, i, words) word_before ((t), (i), (words), G_N_ELEMENTS (words))

/* Nothing but blanks. */
static gboolean at_once (const Text *t, int from, int to)
{
  while (from < to && (blank (t->c[from]) || t->c[from] == '#'))
    from++;
  return from >= to;
}

/* A word and its number, and between them no more than signs, "is" or "number". */
static gboolean joined (const Text *t, int from, int to)
{
  if (bare (t, from, to)) {
    for (int i = from; i < to; i++)
      if (comma (t->c[i]))
        return FALSE;
    return TRUE;
  }
  while (from < to && !in_word (t->c[from]))
    from++;
  const int end = MAX (ANY (t, from, that_is), ANY (t, from, number_words));
  return end > 0 && end <= to && bare (t, end, to);
}

/* A web or mail address has digits of its own; they are nobody's code. */
static void hide_addresses (Text *t)
{
  for (int i = 0; i < t->n;) {
    int from = i;
    gboolean dot = FALSE, slash = FALSE, at = FALSE, letters = FALSE;
    for (; i < t->n && !g_unichar_isspace (t->c[i]); i++) {
      dot |= t->c[i] == '.' && i > from && i + 1 < t->n && latin (t->c[i + 1]) && in_word (t->c[i - 1]);
      slash |= t->c[i] == '/';
      at |= t->c[i] == '@' && i > from;
      letters |= latin (t->c[i]);
    }
    if (letters && dot && (slash || at || t->low[from] == 'w'))
      for (int k = from; k < i; k++)
        t->c[k] = t->low[k] = '_';
    while (i < t->n && g_unichar_isspace (t->c[i]))
      i++;
  }
}

/* The last line of a text for a web page: "@example.com #482913" says it outright. */
static char *for_web (const Text *t)
{
  for (int i = 0; i < t->n; i++) {
    if (t->c[i] != '@' || (i > 0 && t->c[i - 1] != '\n' && !blank (t->c[i - 1])))
      continue;
    int k = i + 1;
    while (k < t->n && (in_word (t->c[k]) || t->c[k] == '.' || t->c[k] == '-'))
      k++;
    if (k == i + 1 || k + 1 >= t->n || !blank (t->c[k]) || t->c[k + 1] != '#')
      continue;
    GString *s = g_string_new (NULL);
    for (k += 2; k < t->n && (digit (t->c[k]) || latin (t->c[k])); k++)
      g_string_append_c (s, (char) t->c[k]);
    if (s->len >= 4 && s->len <= 12)
      return g_string_free (s, FALSE);
    g_string_free (s, TRUE);
  }
  return NULL;
}

/* ---- numbers ---- */

/* A word of a list directly at one side of [from, to), with a blank in between or not. */
static gboolean beside (const Text *t, int from, int to, const char *const *words, guint n)
{
  int i = to;
  while (i < t->n && blank (t->c[i]))
    i++;
  if (any (t, i, words, n) > 0)
    return TRUE;
  /* In front of it: the word that ends there, "Rs." with its dot too. */
  i = from;
  while (i > 0 && (blank (t->c[i - 1]) || t->c[i - 1] == '.'))
    i--;
  int start = i;
  while (start > 0 && in_word (t->c[start - 1]))
    start--;
  return start < i && any (t, start, words, n) == i;
}

/* Whether the number at [from, to) can be a code by what stands directly around it. */
static gboolean looks_free (const Text *t, int from, int to)
{
  gunichar before = from > 0 ? t->c[from - 1] : ' ', after = to < t->n ? t->c[to] : ' ';
  gunichar before2 = from > 1 ? t->c[from - 2] : ' ', after2 = to + 1 < t->n ? t->c[to + 1] : ' ';
  /* +31…, ****1234, x1234, …1234 */
  if (before == '+' || before == '*' || before == 0x2022 || before == 0x2026 || clings (before) || clings (after))
    return FALSE;
  /* 1.234,56   14:05   12/03   12.03.2026   50% */
  if (before == '/' || ((before == '.' || before == ',' || before == ':') && digit (before2)))
    return FALSE;
  if (after == '/' || after == '%' || (blank (after) && after2 == '%') ||
      ((after == '.' || after == ',' || after == ':') && digit (after2)))
    return FALSE;
  /* € 25000, $1200, 1500 € */
  int i = from;
  while (i > 0 && blank (t->c[i - 1]))
    i--;
  if (i > 0 && g_unichar_type (t->c[i - 1]) == G_UNICODE_CURRENCY_SYMBOL)
    return FALSE;
  i = to;
  while (i < t->n && blank (t->c[i]))
    i++;
  if (i < t->n && g_unichar_type (t->c[i]) == G_UNICODE_CURRENCY_SYMBOL)
    return FALSE;
  if (beside (t, from, to, money_words, G_N_ELEMENTS (money_words)) || ANY (t, i, unit_words) > 0)
    return FALSE;
  /* 1234 AB, a Dutch address */
  if (to - from == 4 && blank (after) && to + 2 < t->n && after2 < 0x80 && g_unichar_isupper (after2) &&
      g_unichar_isupper (t->c[to + 2]) && (to + 3 >= t->n || !in_word (t->c[to + 3])))
    return FALSE;
  return TRUE;
}

static gboolean like_a_year (const Number *x)
{
  return x->to - x->from == 4 && (g_str_has_prefix (x->value, "19") || g_str_has_prefix (x->value, "20"));
}

static void number_clear (gpointer x) { g_free (((Number *) x)->value); }

/* One number, or a group of them that belong together, from i on; gives its end. */
static int read_number (const Text *t, int i, Number *x)
{
  g_autoptr (GString) all = g_string_new (NULL), shape = g_string_new (NULL);
  int from = i, letters = 0, small = 0, digits = 0, row = 0;
  gboolean vowel = FALSE, word = FALSE;
  gunichar between = 0;
  for (;;) {
    int start = i;
    for (; i < t->n && (digit (t->c[i]) || latin (t->c[i])); i++) {
      if (digit (t->c[i])) {
        digits++;
        row = 0;
        vowel = FALSE;
      } else {
        letters++, row++;
        small += t->c[i] >= 'a';
        vowel |= strchr ("aeiouy", (char) t->low[i]) != NULL;
        word |= row >= 4 && vowel;
      }
      g_string_append_c (all, (char) t->c[i]);
    }
    g_string_append_c (shape, (char) MIN ('0' + (i - start), 'z'));
    /* Does another group follow? After a blank only digits after digits; after a dash letters too. */
    gboolean line = i < t->n && dash (t->c[i]), gap = i < t->n && blank (t->c[i]) && !letters;
    if (i + 1 >= t->n || !(line || gap) || (between && between != t->c[i]) ||
        !(digit (t->c[i + 1]) || (line && latin (t->c[i + 1]))))
      break;
    if (gap) {
      int k = i + 1;
      while (k < t->n && digit (t->c[k]))
        k++;
      if (k < t->n && (latin (t->c[k]) || t->c[k] == ':' || t->c[k] == '/'))
        break;                /* "482913 14:05", "4829 3rd" */
    }
    between = t->c[i++];
    if (letters)
      g_string_append_c (all, '-');
  }
  *x = (Number) { .from = from, .to = i };
  const char *line = strchr (all->str, '-');
  if (letters && line && line - all->str == letters && letters <= 3 && line[1] && strspn (line + 1, "0123456789") == strlen (line + 1)) {
    /* G-729104: what is in front of the dash is printed on the page already. */
    x->value = g_strdup (line + 1);
    x->fits = strlen (x->value) >= 4 && strlen (x->value) <= 8 && small == 0;
  } else if (letters) {
    x->value = g_strdup (all->str);
    x->mixed = TRUE;
    /* SUMMER25 is a word, and one for a shop's till. */
    x->fits = digits > 0 && small == 0 && !word && all->len >= 4 && all->len <= 10;
    x->brief = all->len == 4;
  } else {
    /* Whole, or 551 207, 12 34 56. As 482-91, 4829-1376, 12 34 56 78 or 4 8 2 9 only close behind its word.
     * Any other grouping is a number to call, or a date. */
    x->value = g_strdup (all->str);
    x->loose = strcmp (shape->str, "32") == 0 || strcmp (shape->str, "44") == 0 || strcmp (shape->str, "2222") == 0 ||
               (shape->len > 1 && strspn (shape->str, "1") == shape->len);
    x->fits = digits >= 4 && digits <= 8 &&
              (shape->len == 1 || x->loose || strcmp (shape->str, "33") == 0 || strcmp (shape->str, "222") == 0);
  }
  x->fits = x->fits && looks_free (t, from, i);
  return i;
}

/* ---- all of it ---- */

/* All words of all lists, by the letter they begin with: there are hundreds, and every place in
 * every text is looked at. */
typedef struct { const char *word; Kind kind; } Word;

static const GArray *words_with (gunichar first)
{
  static const struct { const char *const *words; guint n; Kind kind; } lists[] = {
    { for_code, G_N_ELEMENTS (for_code), CODE }, { for_other, G_N_ELEMENTS (for_other), OTHER },
    { for_thing, G_N_ELEMENTS (for_thing), THING }, { for_other_before, G_N_ELEMENTS (for_other_before), OTHER_BEFORE },
    { for_call, G_N_ELEMENTS (for_call), CALL }, { for_whom, G_N_ELEMENTS (for_whom), WHOM }, { for_till, G_N_ELEMENTS (for_till), TILL },
    { no_code, G_N_ELEMENTS (no_code), NO_CODE }, { to_use, G_N_ELEMENTS (to_use), USE }, { to_confirm, G_N_ELEMENTS (to_confirm), CONFIRM },
  };
  static GHashTable *by_first;
  if (!by_first) {
    by_first = g_hash_table_new (NULL, NULL);
    for (guint k = 0; k < G_N_ELEMENTS (lists); k++)
      for (guint i = 0; i < lists[k].n; i++) {
        Word w = { lists[k].words[i], lists[k].kind };
        gpointer letter = GUINT_TO_POINTER (g_utf8_get_char (*w.word == '*' ? w.word + 1 : w.word));
        GArray *with = g_hash_table_lookup (by_first, letter);
        if (!with)
          g_hash_table_insert (by_first, letter, with = g_array_new (FALSE, FALSE, sizeof (Word)));
        g_array_append_val (with, w);
      }
  }
  return g_hash_table_lookup (by_first, GUINT_TO_POINTER (first));
}

static GArray *find_labels (const Text *t)
{
  GArray *labels = g_array_new (FALSE, FALSE, sizeof (Label));
  for (int i = 0; i < t->n; i++) {
    Label l = { .from = i, .to = -1 };
    /* The longest that stands here; of two the same, the one from the first list. */
    const GArray *with = words_with (t->low[i]);
    for (guint k = 0; with && k < with->len; k++) {
      const Word *w = &g_array_index (with, Word, k);
      int to = match (t, i, w->word);
      if (to > l.to) {
        l.to = to;
        l.kind = w->kind;
      }
    }
    if (l.to <= i)
      continue;
    const int next = l.to;
    /* A word that may go on is one to its end, where words have blanks between them. There may be
     * another inside: "verificatie|code". */
    while (l.to < t->n && in_word (t->c[l.to]) && !digit (t->c[l.to]) && t->c[l.to] < 0x0E00)
      l.to++;
    g_array_append_val (labels, l);
    i = next - 1;
  }
  /* "Discount code", "code promo", "código de descuento", "zip code": then it is no code for us. */
  for (guint i = 0; i < labels->len; i++) {
    const Label *not = &g_array_index (labels, Label, i);
    if (not->kind != TILL && not->kind != NO_CODE)
      continue;
    for (guint k = 0; k < labels->len; k++) {
      Label *l = &g_array_index (labels, Label, k);
      if (l->kind == CODE && ((l->from >= not->to && l->from - not->to <= 2) || (not->from >= l->to && not->from - l->to <= 5)))
        l->kind = OTHER;
    }
  }
  return labels;
}

static gboolean something_else (Kind kind) { return kind == OTHER || kind == THING || kind == TILL || kind == NO_CODE; }

/* How many words stand between two places; -1: one of them is in the list. */
static int words_between (const Text *t, int from, int to, const char *const *none_of, guint n)
{
  int words = 0;
  for (int i = from; i < to; i++) {
    if (!in_word (t->c[i]) || (i > 0 && in_word (t->c[i - 1])))
      continue;
    if (any (t, i, none_of, n) > 0)
      return -1;
    words++;
  }
  return words;
}
#define WORDS_BETWEEN(t, from, to, none_of) words_between ((t), (from), (to), (none_of), G_N_ELEMENTS (none_of))

/* "Your code for the room …", "code WhatsApp …": the one at k only says what the code in front of it is for, and
 * the number is the code. Not when that number follows at once: "OTP for order 4829133". */
static gboolean says_what_for (const Text *t, const Label *l, int k, int number)
{
  int c = k - 1;
  while (c >= 0 && l[c].kind == CONFIRM)
    c--;
  if (c < 0 || l[c].kind != CODE || l[k].kind == CALL || l[k].kind == WHOM || l[k].from - l[c].to > 40 || broken (t, l[c].to, l[k].from))
    return FALSE;
  int first = l[c].to;
  while (first < l[k].from && !in_word (t->c[first]))
    first++;
  for (int i = l[c].to; i < l[k].from; i++)
    if (digit (t->c[i]) || colon (t->c[i]) || comma (t->c[i]))
      return FALSE;
  const int words = WORDS_BETWEEN (t, l[c].to, l[k].from, and_words);
  if (words < 0 || (words > 1 && ANY (t, first, for_what) < 0))
    return FALSE;
  return !at_once (t, l[k].to, number) || (l[k].kind == THING && words == 0);
}

/* "… of 4500", "sent to 48291376". But "to" is "is" in Polish, and so is "on" in Finnish and Estonian. */
static gboolean follows_no_code (const Text *t, int from)
{
  static const char *const to[] = { "to", "on" };
  static const char *const is[] = { "*kod", "twój", "twoj", "hasło", "haslo", "*koodi", "*koodisi", "*kood", "salasana" };
  if (WORD_BEFORE (t, from, no_code_after))
    return TRUE;
  if (!WORD_BEFORE (t, from, to))
    return FALSE;
  for (int i = 0; i < from; i++)
    if (ANY (t, i, is) > 0)
      return FALSE;
  return TRUE;
}

/* "…: 482913", "… is 482913". */
static gboolean led_in (const Text *t, int from)
{
  int i = from;
  while (i > 0 && !in_word (t->c[i - 1]) && !colon (t->c[i - 1]) && t->c[i - 1] != '\n' && !comma (t->c[i - 1]))
    i--;
  return i > 0 && (colon (t->c[i - 1]) || WORD_BEFORE (t, i, that_is));
}

/* A sentence, or a line, of its own. Not the answer to a question: "Not you? 48291376" is a number to call. */
static gboolean alone (const Text *t, int from, int to)
{
  for (; from > 0 && !broken (t, from - 1, from); from--)
    if (in_word (t->c[from - 1]))
      return FALSE;
  if (from > 0 && (t->c[from - 1] == '?' || t->c[from - 1] == 0xFF1F || t->c[from - 1] == 0x061F))
    return FALSE;
  for (; to < t->n && !broken (t, to, to + 1); to++)
    if (in_word (t->c[to]))
      return FALSE;
  return TRUE;
}

/* "Pincode 110001": in India that is where somebody lives. */
static gboolean postal (const Text *t, const Label *l, const Number *x)
{
  static const char *const pin[] = { "pin", "pincode", "pin code" };
  return x->to - x->from == 6 && at_once (t, l->to, x->from) && ANY (t, l->from, pin) == l->to;
}

/* "Seat 48291, booking code follows", "username 48291 and your password": what comes then is about something else. */
static gboolean goes_on_behind (const Text *t, int from, int to)
{
  for (int i = from; i < to; i++)
    if (comma (t->c[i]) || t->c[i] == ';')
      return TRUE;
  return WORDS_BETWEEN (t, from, to, and_words) < 0;
}

/* How sure it is that this number is the code: 0 when it is none. */
static int judge (const Text *t, GArray *labels, const Number *x, gboolean named)
{
  /* The sentence does not end with these: "do not share your code with anyone 4829". */
  static const char *const goes_on[] = { "with", "or", "and", "was", "has", "have", "will", "not", "met", "of", "mit", "oder", "ou", "o" };
  Label *l = &g_array_index (labels, Label, 0);
  const int from = x->from, to = x->to, len = strlen (x->value);
  int line = from;
  while (line > 0 && blank (t->c[line - 1]))
    line--;
  const gboolean starts_line = line == 0 || t->c[line - 1] == '\n';

  /* The nearest word in front of it that is not used up. A line of its own under "Your code:" is as
   * good as behind it. */
  int mine = -1;
  for (int k = (int) labels->len - 1; k >= 0 && mine < 0; k--) {
    if (l[k].to > from || l[k].used || l[k].kind == USE || l[k].kind == CONFIRM || (l[k].kind == WHOM && !joined (t, l[k].to, from)))
      continue;
    if (broken (t, l[k].to, from) && !(starts_line && bare (t, l[k].to, from)))
      break;
    if (l[k].kind == CODE || !says_what_for (t, l, k, from))
      mine = k;
  }
  if (mine >= 0 && l[mine].kind != CODE) {
    /* "Your card ending in" is several words for one number. */
    for (int k = mine; k >= 0 && l[k].kind != CODE; k--)
      l[k].used = l[k].used || (l[k].kind != USE && l[k].kind != CONFIRM);
    return 0;
  }
  if (!x->fits || follows_no_code (t, from))
    return 0;
  /* "20% off with code SAVE20", "code SAVE20 at checkout" */
  for (guint k = 0; k < labels->len; k++)
    if (l[k].kind == TILL && !(l[k].from >= to ? broken (t, to, l[k].from) : broken (t, l[k].to, from)))
      return 0;
  if (x->brief && !(mine >= 0 && joined (t, l[mine].to, from)))
    return 0;
  if (mine >= 0) {
    const int far = from - l[mine].to, words = WORDS_BETWEEN (t, l[mine].to, from, goes_on);
    if (postal (t, &l[mine], x))
      return 0;
    if ((joined (t, l[mine].to, from) || led_in (t, from)) && !(x->mixed && far > 40)) {
      l[mine].used = TRUE;
      return 250 - MIN (far, 100);
    }
    /* A few words between them may be about the code ("code de sécurité 482913"), or about anything. */
    gboolean more = FALSE;
    for (int i = l[mine].to; i < from; i++)
      more |= digit (t->c[i]) || comma (t->c[i]) || colon (t->c[i]);
    if (!more && words >= 0 && words <= 4 && far <= 40 && !like_a_year (x) && !(x->loose && far > 8))
      return 140 - far;
  }

  /* Behind it: "… is your code". */
  for (guint k = 0; k < labels->len; k++) {
    if (l[k].from < to || !(l[k].kind == CODE || something_else (l[k].kind)))
      continue;
    if (broken (t, to, l[k].from))
      break;
    if (l[k].kind != CODE && k + 1 < labels->len && l[k + 1].kind == CODE && l[k + 1].from - l[k].to <= 1)
      continue;                  /* "… is your WhatsApp code" */
    if (l[k].kind != CODE || (like_a_year (x) && l[k].from - to > 30) || (x->loose && l[k].from - to > 9) || goes_on_behind (t, to, l[k].from))
      return 0;
    return 100 - MIN (l[k].from - to, 60);
  }
  /* "Use 0452 to confirm", "To log in, enter 0452". */
  for (guint k = 0; k < labels->len; k++) {
    if (l[k].kind != USE || l[k].to > from || from - l[k].to > 16 || broken (t, l[k].to, from))
      continue;
    for (guint m = 0; m < labels->len; m++)
      if (l[m].kind == CONFIRM && ((l[m].from >= to && l[m].from - to < 80 && !broken (t, to, l[m].from)) ||
                                   (l[m].to <= l[k].from && l[k].from - l[m].to < 40 && !broken (t, l[m].to, l[k].from))))
        return 30;
  }
  /* The word is in another sentence: then the number has to be all there is in its own. */
  if (named && !x->mixed && !x->loose && !like_a_year (x) && alone (t, from, to))
    return len == 6 ? 15 : 10;
  return 0;
}

char *text_code (const char *text)
{
  if (!text || !g_utf8_validate (text, -1, NULL))
    return NULL;
  g_autofree Text *t = g_new (Text, 1);
  int digits = 0, others = 0;
  t->n = 0;
  for (const char *p = text; *p && t->n < LONGEST; p = g_utf8_next_char (p)) {
    gunichar c = g_utf8_get_char (p);
    /* The marks for the direction of writing are between the words, and say nothing here. */
    if ((c >= 0x200B && c <= 0x200F) || (c >= 0x202A && c <= 0x202E) || (c >= 0x2066 && c <= 0x2069) || c == 0xFEFF)
      continue;
    int v = g_unichar_digit_value (c);
    if (v >= 0) {
      c = '0' + v;
      digits++;
    } else if (!g_unichar_isspace (c) && !dash (c)) {
      others++;
    }
    t->c[t->n] = c;
    t->low[t->n++] = g_unichar_tolower (c);
  }
  if (!digits)
    return NULL;
  char *best = for_web (t);
  if (best)
    return best;
  hide_addresses (t);

  /* The numbers first. Most texts with digits in them have a time or an amount, and nothing that
   * could be a code: then nobody has to look at their words. */
  g_autoptr (GArray) numbers = g_array_new (FALSE, FALSE, sizeof (Number));
  g_array_set_clear_func (numbers, number_clear);
  gboolean fits = FALSE;
  for (int i = 0; i < t->n; i++) {
    int k = i;
    while (k < t->n && latin (t->c[k]))
      k++;
    if (k > i && !(k < t->n && (digit (t->c[k]) || dash (t->c[k])))) {
      i = k - 1;                 /* a word */
      continue;
    }
    if (k == i && !digit (t->c[i]))
      continue;
    Number x;
    int end = read_number (t, i, &x);
    gboolean number = FALSE;
    for (int j = i; j < end; j++)
      number |= digit (t->c[j]);
    if (number) {
      g_array_append_val (numbers, x);
      fits |= x.fits;
      i = end - 1;
    } else {
      /* Words. Only the first of several with dashes is passed: a number may hang on the next. */
      number_clear (&x);
      i = k - 1;
    }
  }
  if (!fits)
    return NULL;

  g_autoptr (GArray) labels = find_labels (t);
  gboolean named = FALSE;
  for (guint i = 0; i < labels->len; i++)
    named |= g_array_index (labels, Label, i).kind == CODE;
  int most = 0;
  for (guint i = 0; i < numbers->len; i++) {
    Number *x = &g_array_index (numbers, Number, i);
    int points = judge (t, labels, x, named);
    /* Nothing else in the whole text: somebody sends just the number that was asked for. */
    if (!points && !others && x->fits && x->to - x->from >= digits)
      points = 1;
    if (points > most) {
      most = points;
      g_free (best);
      best = g_strdup (x->value);
    }
  }
  return best;
}
