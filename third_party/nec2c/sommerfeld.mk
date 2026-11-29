# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 The Sommerfeld contributors
#
# Sommerfeld's build of the vendored nec2c. Upstream's autotools files are
# kept untouched; this file replaces them so the same command works on
# Linux, macOS and Windows (MinGW-w64 gcc; MSVC cannot compile C99 complex).
#
#   make -f sommerfeld.mk [OUT=dir] [CC=gcc]
#
# The binary is written to $(OUT)/nec2c (nec2c.exe on Windows).

CC      ?= cc
OUT     ?= ../../target/nec2c
NEC2C_VERSION := 1.3.3
SOMMERFELD_PATCHES := 0001 0002 0003

SRCS := calculations.c geometry.c input.c matrix.c network.c shared.c \
        fields.c ground.c main.c misc.c radiation.c somnec.c

# -fcx-limited-range skips C99 Annex G inf/NaN recovery in complex multiply
# and divide (__muldc3); results for finite values are unchanged (M0 check).
CFLAGS  ?= -O3 -fcx-limited-range
CFLAGS  += -std=gnu99 -w \
           '-DPACKAGE_STRING="nec2c $(NEC2C_VERSION) (sommerfeld patches $(SOMMERFELD_PATCHES))"'
LDLIBS  += -lm

ifeq ($(OS),Windows_NT)
  EXE := .exe
  # Static, so the sidecar needs no MinGW runtime DLLs next to it.
  LDFLAGS += -static
endif

BIN := $(OUT)/nec2c$(EXE)

.PHONY: all clean
all: $(BIN)

$(BIN): $(SRCS) nec2c.h shared.h sommerfeld.mk
	@mkdir -p $(OUT)
	$(CC) $(CFLAGS) $(LDFLAGS) -o $@ $(SRCS) $(LDLIBS)

clean:
	rm -f $(BIN)
