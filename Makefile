PREFIX ?= $(HOME)/.local
DESTDIR ?=
CARGO ?= cargo

BINDIR := $(PREFIX)/bin
DATADIR := $(PREFIX)/share
APPDIR := $(DATADIR)/libre-download-manager

APP_ID := io.github.habibium.LibreDownloadManager
DATA := apps/linux/data

PROGRAMS := ldm ldmd ldm-gtk ldm-native-host
ICONS := scalable/apps/$(APP_ID).svg symbolic/apps/$(APP_ID)-symbolic.svg
EXTENSION := $(patsubst extension/%,%,$(wildcard extension/*.* extension/icons/*.png))

INSTALLED := \
	$(PROGRAMS:%=$(BINDIR)/%) \
	$(ICONS:%=$(DATADIR)/icons/hicolor/%) \
	$(DATADIR)/applications/$(APP_ID).desktop \
	$(DATADIR)/metainfo/$(APP_ID).metainfo.xml \
	$(APPDIR)/register-browsers.sh \
	$(EXTENSION:%=$(APPDIR)/extension/%)

# Only caches that exist: without one, desktops read the directories themselves.
define refresh_caches
if [ -f "$(DATADIR)/icons/hicolor/icon-theme.cache" ]; then \
	gtk-update-icon-cache -qtf "$(DATADIR)/icons/hicolor" || true; fi; \
if [ -f "$(DATADIR)/applications/mimeinfo.cache" ]; then \
	update-desktop-database -q "$(DATADIR)/applications" || true; fi
endef

.PHONY: all build install uninstall test test-rust test-extension test-install

all: build

build:
	$(CARGO) build --release --locked -p ldm-cli -p ldmd -p ldm-gtk -p ldm-native-host

install: build
	for program in $(PROGRAMS); do \
		install -Dm755 "target/release/$$program" "$(DESTDIR)$(BINDIR)/$$program" || exit 1; \
	done
	for icon in $(ICONS); do \
		install -Dm644 "$(DATA)/icons/hicolor/$$icon" "$(DESTDIR)$(DATADIR)/icons/hicolor/$$icon" || exit 1; \
	done
	for file in $(EXTENSION); do \
		install -Dm644 "extension/$$file" "$(DESTDIR)$(APPDIR)/extension/$$file" || exit 1; \
	done
	install -Dm755 -t "$(DESTDIR)$(APPDIR)" scripts/register-browsers.sh
	install -Dm644 -t "$(DESTDIR)$(DATADIR)/metainfo" $(DATA)/$(APP_ID).metainfo.xml
	install -d "$(DESTDIR)$(DATADIR)/applications"
	@# With the full path, because a desktop's search path often lacks ~/.local/bin.
	sed 's|^Exec=ldm-gtk|Exec=$(BINDIR)/ldm-gtk|' $(DATA)/$(APP_ID).desktop \
		> "$(DESTDIR)$(DATADIR)/applications/$(APP_ID).desktop"
ifeq ($(DESTDIR),)
	@# A running engine is still the old program; the new one continues its downloads.
	@if "$(BINDIR)/ldm" stop | grep -q ^Stopped; then "$(BINDIR)/ldm" list > /dev/null; fi
	@"$(APPDIR)/register-browsers.sh" register "$(BINDIR)/ldm-native-host"
	@$(refresh_caches)
	@echo
	@echo "Installed. To capture browser downloads, load this folder as an extension (see README.md):"
	@echo "  $(APPDIR)/extension"
	@case ":$$PATH:" in *":$(BINDIR):"*) ;; *) \
		echo "$(BINDIR) is not in your PATH, so 'ldm' needs its full path." ;; esac
endif

uninstall:
ifeq ($(DESTDIR),)
	@if [ -x "$(BINDIR)/ldm" ]; then "$(BINDIR)/ldm" stop; fi
	@scripts/register-browsers.sh unregister "$(BINDIR)/ldm-native-host"
endif
	rm -f $(foreach file,$(INSTALLED),"$(DESTDIR)$(file)")
	-@rmdir "$(DESTDIR)$(APPDIR)/extension/icons" "$(DESTDIR)$(APPDIR)/extension" "$(DESTDIR)$(APPDIR)" 2> /dev/null || true
ifeq ($(DESTDIR),)
	@$(refresh_caches)
	@echo
	@echo "Uninstalled. Downloaded files were not touched. The download list and settings remain in"
	@echo "  $${XDG_STATE_HOME:-$$HOME/.local/state}/libre-download-manager"
	@echo "Remove the extension on the browser's extension page."
endif

test: test-rust test-extension test-install

test-rust:
	$(CARGO) test --workspace

# Needs Node.js 22 and Chromium.
test-extension:
	$(CARGO) build -p ldm-cli -p ldmd -p ldm-native-host
	node scripts/test-extension.mjs

test-install:
	scripts/test-install.sh
