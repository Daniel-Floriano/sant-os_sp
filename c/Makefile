# Sant OS, the C build.  make  ->  ./sant_os
CC      ?= cc
CFLAGS  ?= -O2
override CFLAGS += -std=c11 -D_GNU_SOURCE -Wall -Wextra
PREFIX  ?= /usr/local
SRC      = main.c views.c reader.c epub.c vcard.c files.c state.c image.c input.c term.c text.c sound.c network.c
LDLIBS  += -lm -lpthread -ldl
OBJ      = $(SRC:.c=.o)

sant_os: $(OBJ)
	$(CC) $(CFLAGS) $(LDFLAGS) -o $@ $(OBJ) $(LDLIBS)

$(OBJ): sant_os.h calendar.h
image.o epub.o: third_party/stb_image.h
image.o: override CFLAGS += -Wno-unused-function
sound.o: sound_data.h

install: sant_os
	install -Dm755 sant_os $(DESTDIR)$(PREFIX)/bin/sant_os

clean:
	rm -f sant_os $(OBJ)

.PHONY: install clean
