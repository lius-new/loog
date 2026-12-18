SHELL := /bin/sh
.DEFAULT_GOAL := all
.DELETE_ON_ERROR:

MODE ?= debug
BUILD_DIR := build/$(MODE)
STAGING := $(BUILD_DIR)/stage
PREFIX ?= /opt/fixture
CC ?= cc
AR ?= ar
CPPFLAGS += -Iinclude
CFLAGS ?= -Wall -Wextra -std=c17
LDFLAGS ?=

ifeq ($(MODE),release)
CFLAGS += -O2 -DNDEBUG
else ifeq ($(MODE),debug)
CFLAGS += -O0 -g
else
$(error Unknown MODE: $(MODE))
endif

SOURCES := $(wildcard src/*.c)
OBJECTS := $(patsubst src/%.c,$(BUILD_DIR)/%.o,$(SOURCES))
DEPFILES := $(OBJECTS:.o=.d)
LIBRARY := $(BUILD_DIR)/libservice.a
PROGRAM := $(BUILD_DIR)/service
TEST_NAMES := parser storage router

.PHONY: all clean check test install package explain
all: $(PROGRAM)

$(BUILD_DIR):
	@mkdir -p "$@"

$(BUILD_DIR)/%.o: src/%.c | $(BUILD_DIR)
	$(CC) $(CPPFLAGS) $(CFLAGS) -MMD -MP -c "$<" -o "$@"

$(LIBRARY): $(filter-out $(BUILD_DIR)/main.o,$(OBJECTS))
	$(AR) rcs "$@" $^

$(PROGRAM): $(BUILD_DIR)/main.o $(LIBRARY)
	$(CC) $(LDFLAGS) -o "$@" $^

# Define test targets with distinct dependency sets.
define TEST_template
$(BUILD_DIR)/test-$(1): tests/$(1).c $(LIBRARY) | $(BUILD_DIR)
	$$(CC) $$(CPPFLAGS) $$(CFLAGS) -o "$$@" "$$<" $$(LIBRARY)

.PHONY: test-$(1)
test-$(1): $(BUILD_DIR)/test-$(1)
	@"$$<" --fixture tests/data/$(1)
endef

$(foreach test,$(TEST_NAMES),$(eval $(call TEST_template,$(test))))

test: $(addprefix test-,$(TEST_NAMES))

check:
	@set -eu; \
	for source in $(SOURCES); do \
		$(CC) $(CPPFLAGS) $(CFLAGS) -fsyntax-only "$$source"; \
	done

install: $(PROGRAM)
	@mkdir -p "$(STAGING)$(PREFIX)/bin"
	cp "$<" "$(STAGING)$(PREFIX)/bin/service"
	@mkdir -p "$(STAGING)$(PREFIX)/share/service"
	cp README.md "$(STAGING)$(PREFIX)/share/service"

PACKAGE := $(BUILD_DIR)/service-$(MODE).tar.gz
$(PACKAGE): install
	tar --directory="$(STAGING)" -czf "$@" .

package: $(PACKAGE)
	@printf 'Package: %s\n' "$<"

explain:
	@printf 'CFLAGS = %s\nobjects = %s\n' "$(CFLAGS)" "$(OBJECTS)"
	@printf 'Unbuilt: %s\n' "$(filter-out $(wildcard $(OBJECTS)),$(OBJECTS))"

clean:
	@test -n "$(BUILD_DIR)" && rm -rf -- "$(BUILD_DIR)"

-include $(DEPFILES)
