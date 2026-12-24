# Runs every test suite of the repository (see tests/run_all.sh and docs/regras/testes.md), installs or
# uninstalls the nick in PREFIX (see install/install.sh and README.md), and installs the
# development tools pinned in install/dev_deps.txt (dev-deps, see install/dev_deps.sh). `make`
# alone runs the tests: it never installs anything.
.DEFAULT_GOAL := test
PREFIX ?= $(HOME)/.local

.PHONY: test
.PHONY: install uninstall
.PHONY: dev-deps
.NOTPARALLEL:

test:
	@bash tests/run_all.sh

install:
	@bash install/install.sh install --prefix "$(PREFIX)"

uninstall:
	@bash install/install.sh uninstall --prefix "$(PREFIX)"

dev-deps:
	@bash install/dev_deps.sh
