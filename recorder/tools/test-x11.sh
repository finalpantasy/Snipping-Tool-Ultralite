#!/bin/sh
set -eu
# Never let an integration test inherit a real display.
unset DISPLAY WAYLAND_DISPLAY
exec xvfb-run -a -s '-screen 0 320x200x24 -noreset -nolisten tcp' \
    sh -ec 'export UL_TEST_DISPLAY="$DISPLAY"; exec cargo test --locked --test x11 -- --ignored --test-threads=1'
