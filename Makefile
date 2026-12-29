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
LICENSES := LICENSE LICENSE-EXCEPTION licenses/rust-libraries.txt
VERSION := $(shell sed -n 's/^  "version": "\(.*\)",$$/\1/p' extension/manifest.json)
XPI := target/libre-download-manager-$(VERSION).xpi

# With -beta.1 and the like, which browsers do not take.
RELEASE := $(shell sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
DIST := target/dist
PACKAGE := libre-download-manager-$(RELEASE)
LINUX_PACKAGE := $(PACKAGE)-linux-$(shell uname -m)

# A Firefox binary; an archive from mozilla.org will do.
FIREFOX ?= firefox

# Where bash and fish look by themselves; for zsh, see README.md.
BASH_COMPLETION := $(DATADIR)/bash-completion/completions/ldm
ZSH_COMPLETION := $(DATADIR)/zsh/site-functions/_ldm
FISH_COMPLETION := $(DATADIR)/fish/vendor_completions.d/ldm.fish

INSTALLED := \
	$(PROGRAMS:%=$(BINDIR)/%) \
	$(ICONS:%=$(DATADIR)/icons/hicolor/%) \
	$(DATADIR)/applications/$(APP_ID).desktop \
	$(DATADIR)/metainfo/$(APP_ID).metainfo.xml \
	$(BASH_COMPLETION) $(ZSH_COMPLETION) $(FISH_COMPLETION) \
	$(APPDIR)/register-browsers.sh \
	$(EXTENSION:%=$(APPDIR)/extension/%) \
	$(addprefix $(APPDIR)/licenses/,$(notdir $(LICENSES)))

# Only caches that exist: without one, desktops read the directories themselves.
define refresh_caches
if [ -f "$(DATADIR)/icons/hicolor/icon-theme.cache" ]; then \
	gtk-update-icon-cache -qtf "$(DATADIR)/icons/hicolor" || true; fi; \
if [ -f "$(DATADIR)/applications/mimeinfo.cache" ]; then \
	update-desktop-database -q "$(DATADIR)/applications" || true; fi
endef

.PHONY: all build xpi dist dist-android dist-windows dist-mac install uninstall test test-rust test-extension test-extension-firefox test-install test-torrents test-linux-ui

all: build

build:
	$(CARGO) build --release --locked -p ldm-cli -p ldmd -p ldm-gtk -p ldm-native-host

# The extension as one file for Firefox. Unsigned, so only some editions keep it; see README.md.
xpi: $(XPI)

$(XPI): $(addprefix extension/,$(EXTENSION)) LICENSE Makefile
	mkdir -p target
	rm -f "$@"
	cd extension && zip -qX "../$@" $(EXTENSION)
	zip -qX "$@" LICENSE
	@echo "Built $@"

# What a release offers for Linux and browsers.
# Paths of the computer that builds a release stay out of the programs.
PLAIN_PATHS = --remap-path-prefix=$(or $(CARGO_HOME),$(HOME)/.cargo)=/cargo \
	--remap-path-prefix=$(shell rustc --print sysroot)=/rust --remap-path-prefix=$(CURDIR)=.

dist dist-android: export RUSTFLAGS = $(PLAIN_PATHS)

dist: build xpi
	rm -rf target/stage
	$(MAKE) --no-print-directory install DESTDIR="$(CURDIR)/target/stage/$(LINUX_PACKAGE)" PREFIX= > /dev/null
	install -m755 packaging/linux/install.sh "target/stage/$(LINUX_PACKAGE)"
	install -m644 LICENSE LICENSE-EXCEPTION "target/stage/$(LINUX_PACKAGE)"
	mkdir -p $(DIST) target/stage/$(PACKAGE)-extension
	tar -C target/stage --sort=name --owner=0 --group=0 --numeric-owner -czf $(DIST)/$(LINUX_PACKAGE).tar.gz $(LINUX_PACKAGE)
	cp -r "target/stage/$(LINUX_PACKAGE)/share/libre-download-manager/extension/." target/stage/$(PACKAGE)-extension
	cp LICENSE target/stage/$(PACKAGE)-extension
	rm -f $(DIST)/$(PACKAGE)-chromium.zip
	cd target/stage && zip -qrX "$(CURDIR)/$(DIST)/$(PACKAGE)-chromium.zip" $(PACKAGE)-extension
	cp $(XPI) $(DIST)/$(PACKAGE)-firefox.xpi

# For Android; docs/android.md says what that needs and how to sign.
dist-android:
	cd apps/android && ./gradlew assembleRelease
	mkdir -p $(DIST)
	for abi in arm64-v8a armeabi-v7a x86_64 universal; do \
		cp "apps/android/app/build/outputs/apk/release/app-$$abi-release.apk" \
			"$(DIST)/$(PACKAGE)-android-$$abi.apk" || exit 1; \
	done

# On a Mac that can be reached with SSH, in a folder of its own there: make dist-mac MAC=host
MAC ?=
MAC_DIR ?= ldm-build
MAC_JOBS ?=
REF ?= HEAD
dist-mac:
	scripts/build-on-mac.sh "$(MAC)" "$(MAC_DIR)" "$(REF)" "$(MAC_JOBS)" $(DIST)

# For Windows, x64 and ARM64; docs/windows-installer.md says what that needs.
dist-windows:
	scripts/windows/dist.sh
	mkdir -p $(DIST)
	for architecture in x64 arm64; do \
		cp "target/installer/LibreDownloadManager-$(RELEASE)-$$architecture-setup.exe" $(DIST) || exit 1; \
	done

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
	install -Dm644 -t "$(DESTDIR)$(APPDIR)/licenses" $(LICENSES)
	install -Dm644 crates/ldm-cli/completions/ldm.bash "$(DESTDIR)$(BASH_COMPLETION)"
	install -Dm644 crates/ldm-cli/completions/_ldm "$(DESTDIR)$(ZSH_COMPLETION)"
	install -Dm644 crates/ldm-cli/completions/ldm.fish "$(DESTDIR)$(FISH_COMPLETION)"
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
	@rm -f "$${XDG_CONFIG_HOME:-$$HOME/.config}/autostart/$(APP_ID).Engine.desktop"
endif
	rm -f $(foreach file,$(INSTALLED),"$(DESTDIR)$(file)")
	-@rmdir "$(DESTDIR)$(APPDIR)/extension/icons" "$(DESTDIR)$(APPDIR)/extension" \
		"$(DESTDIR)$(APPDIR)/licenses" "$(DESTDIR)$(APPDIR)" 2> /dev/null || true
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
	$(CARGO) build -p ldm-cli -p ldmd -p ldm-demo -p ldm-native-host
	node scripts/test-extension.mjs

# Needs Node.js 22, openssl and Firefox: make test-extension-firefox FIREFOX=/path/to/firefox
test-extension-firefox: xpi
	$(CARGO) build -p ldm-cli -p ldmd -p ldm-demo -p ldm-native-host
	FIREFOX="$(FIREFOX)" node scripts/test-extension-firefox.mjs --extension "$(XPI)"

# Exchanges torrents with other clients on this computer. Needs Python with the libtorrent package:
# make test-torrents PYTHON=/path/to/venv/bin/python
PYTHON ?= python3
test-torrents:
	$(CARGO) build -p ldm-torrent --example peer
	cd crates/ldm-torrent/interop && $(CARGO) build
	$(PYTHON) -W ignore scripts/test-torrent-interop.py

test-install:
	scripts/test-install.sh

# Needs sway, grim, xkbcli, at-spi2-core and python-gobject; opens no window on your screen. Leaves out what needs
# wl-copy, yt-dlp or FFmpeg if they are missing.
test-linux-ui:
	$(CARGO) build -p ldm-gtk -p ldmd -p ldm-testserver
	$(CARGO) build -p ldm-demo
	/usr/bin/python3 apps/linux/tests/ui/run.py
