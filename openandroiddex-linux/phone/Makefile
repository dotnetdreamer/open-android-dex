# The program, for one processor. build.sh calls this for each of them, inside the image that has the
# compilers and the headers (Dockerfile); test/run.sh does for the tests, with the sanitizers.
#
#   make OUT=/tmp/x                   /tmp/x/oadx-phone and oadx-stage for the machine this runs on
#   make OUT=/tmp/x TRIPLET=aarch64-linux-gnu        for another one
#   make OUT=/tmp/x tests SAFE=1      the tests' two programs, with everything checked while they run
OUT     ?= build/here
TRIPLET ?=
VERSION := $(shell cat guest/usr/local/lib/oadx-phone/version)

PKG     := pkg-config
ifneq ($(TRIPLET),)
  CC     := $(TRIPLET)-gcc
  PKG    := PKG_CONFIG_LIBDIR=/usr/lib/$(TRIPLET)/pkgconfig:/usr/share/pkgconfig pkg-config
endif

# Twice the same bytes: nothing of the build's own place, day or number goes into the file.
HARDEN   = -fPIE -fstack-protector-strong -D_FORTIFY_SOURCE=2
CFLAGS  ?= -O2 $(HARDEN) -ffunction-sections -fdata-sections
LDFLAGS ?= -pie -s -Wl,--gc-sections,--as-needed,-z,relro,-z,now,--build-id=none
ifeq ($(SAFE),1)
  CFLAGS  := -O1 -g -fsanitize=address,undefined -fno-sanitize-recover=undefined -fno-omit-frame-pointer
  LDFLAGS := -fsanitize=address,undefined
endif

# Time and file sizes have 64 bits on every processor, so the year 2038 is a year like the others.
ALL_C    = -std=gnu11 -D_GNU_SOURCE -D_FILE_OFFSET_BITS=64 -D_TIME_BITS=64 -Wall -Wextra -Werror \
           -Wno-unused-parameter -DOADX_PHONE_VERSION='"$(VERSION)"' -Isrc
GTK_C    := $(shell $(PKG) --cflags gtk+-3.0 gio-unix-2.0)
GTK_L    := $(shell $(PKG) --libs gtk+-3.0 gio-unix-2.0)
GIO_L    := $(shell $(PKG) --libs gio-unix-2.0)
XCB_C    := $(shell $(PKG) --cflags xcb xcb-render)
XCB_L    := $(shell $(PKG) --libs xcb xcb-render)

HEADERS  := $(wildcard src/*.h)
WINDOWS  := $(sort $(wildcard src/ui-*.c))
BEHIND   := $(sort $(filter-out src/main.c $(WINDOWS),$(wildcard src/*.c)))
BEHIND_O := $(BEHIND:src/%.c=$(OUT)/%.o) $(OUT)/words-resource.o
WINDOW_O := $(WINDOWS:src/%.c=$(OUT)/%.o) $(OUT)/ui-resource.o

all: $(OUT)/oadx-phone $(OUT)/oadx-stage

$(OUT)/oadx-phone: $(OUT)/main.o $(BEHIND_O) $(WINDOW_O)
	$(CC) $(LDFLAGS) -o $@ $^ $(GTK_L) -lm

# The window manager of a Linux that has Messages and no desktop. No GTK in it: it is to be small.
$(OUT)/oadx-stage: $(wildcard stage/*.c) stage/stage.h | $(OUT)
	$(CC) -std=gnu11 -D_GNU_SOURCE -Wall -Wextra -Werror -Wno-unused-parameter $(CFLAGS) $(XCB_C) $(LDFLAGS) \
	  -o $@ $(filter %.c,$^) $(XCB_L)

tests: $(OUT)/unit $(OUT)/phone

# phone.c sets the clock on the wall.
$(OUT)/phone: LDFLAGS += -Wl,--wrap=g_get_real_time

$(OUT)/unit $(OUT)/phone: $(OUT)/%: $(OUT)/test-%.o $(BEHIND_O)
	$(CC) $(LDFLAGS) -o $@ $^ $(GIO_L) -lm

$(OUT)/%.o: src/%.c $(HEADERS) | $(OUT)
	$(CC) $(ALL_C) $(CFLAGS) $(GTK_C) -c $< -o $@

$(OUT)/test-%.o: test/%.c $(HEADERS) | $(OUT)
	$(CC) $(ALL_C) $(CFLAGS) $(GTK_C) -c $< -o $@

$(OUT)/%-resource.o: $(OUT)/%-resource.c
	$(CC) $(ALL_C) $(CFLAGS) $(GTK_C) -c $< -o $@

$(OUT)/ui-resource.c: src/ui-gresource.xml $(wildcard src/*.css src/icons/*) | $(OUT)
	glib-compile-resources --generate-source --sourcedir=src --target=$@ $<

$(OUT)/words-resource.c: words/gresource.xml $(wildcard words/*.txt) | $(OUT)
	glib-compile-resources --generate-source --sourcedir=words --target=$@ $<

$(OUT):
	mkdir -p $@

.PHONY: all tests
