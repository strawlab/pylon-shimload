# Builds libpylon-cabi.so/.dylib locally (requires the pylon SDK).
#
# Usage:
#   make                         # build the shim
#   make PYLON_ROOT=/opt/pylon   # override pylon installation path (Linux)
#   make SOURCE_ID=abc123        # override the source revision recorded in the shim
#   make clean                   # remove build artefacts
#
# After building, tell cargo where to find the shim:
#   export PYLON_CABI=$(pwd)/libpylon-cabi.so   # Linux
#   export PYLON_CABI=$(pwd)/libpylon-cabi.dylib # macOS
#   cargo build

UNAME_S := $(shell uname -s)

CXX    ?= g++
CXXSTD ?= -std=c++14

SRC := src/libpylon-cabi.cc
HDR := include/libpylon-cabi.h

# The ABI version is the major version in the SONAME (Linux) and install name
# (macOS). It is read from the header so that the two cannot drift apart.
ABI := $(shell sed -n 's/^\#define PYLON_CABI_VERSION *//p' $(HDR))
ifeq ($(ABI),)
  $(error could not read PYLON_CABI_VERSION from $(HDR))
endif

# Source revision recorded in the shim's build-info string.
SOURCE_ID ?= $(shell git describe --always --dirty --abbrev=12 --exclude '*' 2>/dev/null)
ifeq ($(SOURCE_ID),)
  SOURCE_ID := unknown
endif
DEFINES := -DPYLON_CABI_SOURCE_ID='"$(SOURCE_ID)"'

ifeq ($(UNAME_S),Darwin)
  PYLON_FW    ?= /Library/Frameworks/pylon.framework
  PYLON_INC   := $(PYLON_FW)/Headers
  PYLON_LIB   := $(PYLON_FW)/Libraries

  # -F adds the framework parent so `#include "pylon/Foo.h"` resolves via
  # pylon.framework/Headers/Foo.h through clang's framework search.
  # GenICam headers live under Headers/GenICam/ so add that too.
  CXXFLAGS := $(CXXSTD) -fPIC -O2 -Wall \
              -F$(PYLON_FW)/.. \
              -I$(PYLON_INC)/GenICam \
              -Iinclude

  # The names of the GenICam libraries contain their version, which depends on
  # the version of pylon.
  GENICAM  := $(wildcard $(PYLON_LIB)/libGCBase_*.dylib $(PYLON_LIB)/libGenApi_*.dylib)

  # libpylonbase install name uses @rpath/pylon.framework/..., so rpath must
  # point to the parent directory of the framework, not the Libraries dir.
  LDFLAGS  := -dynamiclib \
              -install_name @rpath/libpylon-cabi.$(ABI).dylib \
              -L$(PYLON_LIB) \
              -Wl,-rpath,$(PYLON_FW)/.. \
              -lpylonbase \
              -lpylonutility \
              $(GENICAM)

  OUT := libpylon-cabi.dylib
else
  PYLON_ROOT  ?= /opt/pylon
  PYLON_INC   := $(PYLON_ROOT)/include
  PYLON_LIB   := $(PYLON_ROOT)/lib

  CXXFLAGS := $(CXXSTD) -fPIC -O2 -Wall \
              -I$(PYLON_INC) \
              -Iinclude

  LDFLAGS  := -shared \
              -Wl,-soname,libpylon-cabi.so.$(ABI) \
              -L$(PYLON_LIB) \
              -Wl,-rpath,$(PYLON_LIB) \
              -lpylonbase \
              -lpylonutility

  OUT := libpylon-cabi.so
endif

.PHONY: all clean

all: $(OUT)

$(OUT): $(SRC) $(HDR)
	$(CXX) $(CXXFLAGS) $(DEFINES) -o $@ $< $(LDFLAGS)
	@echo ""
	@echo "Built $(OUT).  Set the env var before cargo build:"
	@echo "  export PYLON_CABI=\$$(pwd)/$(OUT)"

clean:
	rm -f libpylon-cabi.dylib libpylon-cabi.so
