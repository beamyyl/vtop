# vtop - a system monitor for your terminal
#
#   make                       build
#   make install               install for your user  (~/.local)
#   sudo make install          install system-wide    (/usr)

CARGO   ?= cargo
BIN     := vtop
TARGET  := target/release/$(BIN)

ifeq ($(shell id -u),0)
PREFIX  ?= /usr
else
PREFIX  ?= $(HOME)/.local
endif
BINDIR  ?= $(PREFIX)/bin

# Under sudo, compile as the user who ran sudo: target/ stays theirs and
# their Rust toolchain (e.g. rustup's ~/.cargo/bin) is the one used.
ifneq ($(SUDO_USER),)
SUDO_HOME := $(shell getent passwd $(SUDO_USER) | cut -d: -f6)
AS_USER   := sudo -u $(SUDO_USER) env HOME=$(SUDO_HOME) PATH=$(SUDO_HOME)/.cargo/bin:$(PATH)
endif

.PHONY: all build run test install uninstall dist clean help

all: build

build: ## Build an optimized release binary
ifneq ($(SUDO_USER),)
	@if [ -d target ]; then chown -R $(SUDO_USER): target; fi
endif
	$(AS_USER) $(CARGO) build --release

run: ## Build and run (pass options with ARGS="-c fire")
	$(CARGO) run --release -- $(ARGS)

test: ## Run unit tests
	$(CARGO) test

install: build ## Install the binary (sudo: /usr, else ~/.local)
	install -Dm755 $(TARGET) $(DESTDIR)$(BINDIR)/$(BIN)
	@echo "installed $(DESTDIR)$(BINDIR)/$(BIN)"

uninstall: ## Remove the binary (keeps ~/.config/vtop)
	rm -f $(DESTDIR)$(BINDIR)/$(BIN)

VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
DIST    := vtop-$(VERSION)-$(shell uname -m)-linux

dist: build ## Make a release tarball (binary and README) in target/
	rm -rf target/$(DIST) && mkdir -p target/$(DIST)
	install -m755 $(TARGET) target/$(DIST)/vtop && strip target/$(DIST)/vtop
	install -m644 README.md target/$(DIST)/
	tar -C target -czf target/$(DIST).tar.gz $(DIST)
	cd target && sha256sum $(DIST).tar.gz > $(DIST).tar.gz.sha256
	@echo "made target/$(DIST).tar.gz"

clean: ## Remove build artifacts
ifneq ($(SUDO_USER),)
	rm -rf target
else
	$(CARGO) clean
endif

help: ## Show this help
	@grep -E '^[a-z]+:.*## ' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*## "} {printf "  \033[36m%-10s\033[0m %s\n", $$1, $$2}'
