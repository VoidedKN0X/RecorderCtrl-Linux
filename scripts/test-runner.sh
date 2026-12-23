#!/bin/sh
# Runs a test program under gdb, for GitHub Actions: when it crashes (it did once, see the
# stack size in build.rs) the log shows where, for every thread. The program's own exit code
# is passed on. ci.yml makes cargo use this script.
# Where gdb may not run a program (or isn't there), the tests run without it.
gdb -q -batch -return-child-result -ex run --args true > /dev/null 2>&1 || exec "$@"
exec gdb -q -batch -return-child-result \
  -ex "set pagination off" -ex "set disable-randomization off" -ex "set debuginfod enabled off" \
  -ex "set follow-fork-mode parent" -ex "set detach-on-fork on" \
  -ex "handle SIGPIPE SIG32 SIG33 SIG34 nostop noprint pass" \
  -ex run -ex "info sharedlibrary libgst" -ex "thread apply all backtrace" --args "$@"
