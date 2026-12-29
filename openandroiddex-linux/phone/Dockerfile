# Reproducible build of oadx-phone, the Messages program for the phone's Linux, and of oadx-stage,
# the window manager of a Linux that has no desktop, for the processors a phone can have. See
# build.sh, doc/phone-texts.md and doc/linux-without-a-desktop.md.
#
# Debian 12 on purpose, although the guest is a Void: its C library (2.36), GLib (2.74) and GTK
# (3.24.38) are the oldest of the systems the program has to run on (Void, Debian 12, Ubuntu
# 24.04), so nothing newer than they have can get in. Both the image and the packages are those
# of one day, from Debian's archive of every day: the same bytes come out next year.
FROM debian:bookworm-20261218-slim AS tools

ENV DEBIAN_FRONTEND=noninteractive

RUN rm -f /etc/apt/sources.list /etc/apt/sources.list.d/* \
 && for s in 'debian bookworm' 'debian bookworm-updates' 'debian-security bookworm-security'; do \
      set -- $s; echo "deb [check-valid-until=no] http://snapshot.debian.org/archive/$1/20261218T000000Z $2 main"; \
    done > /etc/apt/sources.list \
 && dpkg --add-architecture arm64 && dpkg --add-architecture armhf \
 && apt-get -o Acquire::Retries=5 update \
 && apt-get -o Acquire::Retries=5 install -y --no-install-recommends \
      gcc libc6-dev gcc-aarch64-linux-gnu gcc-arm-linux-gnueabihf pkgconf make file python3 \
      libgtk-3-dev libgtk-3-dev:arm64 libgtk-3-dev:armhf \
 && rm -rf /var/lib/apt/lists/*

# ---- the programs ----
FROM tools AS build
WORKDIR /phone
COPY Makefile ./
COPY guest/usr/local/lib/oadx-phone/version guest/usr/local/lib/oadx-phone/version
COPY words words
COPY src src
COPY stage stage
COPY check.sh ./
COPY test/words.py test/words.py

# No program with a language that lacks a sentence, or has one for something that is not said any more.
RUN python3 test/words.py check

# Each twice, in different folders: a build that is not the same bytes both times is none.
ARG TRIPLETS="x86_64-linux-gnu aarch64-linux-gnu"
RUN for t in $TRIPLETS; do \
      make -j4 TRIPLET=$t OUT=/tmp/one/$t && make -j4 TRIPLET=$t OUT=/tmp/two/$t || exit 1; \
      case $t in arm-*) a=armv7l ;; *) a=${t%%-*} ;; esac; \
      mkdir -p /out/$a; \
      for p in oadx-phone oadx-stage; do \
        cmp /tmp/one/$t/$p /tmp/two/$t/$p && cp /tmp/one/$t/$p /out/$a/ && ./check.sh $t /out/$a/$p || exit 1; \
      done; \
    done && rm -rf /tmp/one /tmp/two && sha256sum /out/*/*
