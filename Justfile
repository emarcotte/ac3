set windows-shell := ["powershell.exe", "-NoLogo", "-Command"]

test:
    cargo nextest run

test-paged:
    cargo --quiet nextest run --status-level fail --cargo-quiet --color=always 2>&1 | less -RK

test-watch-paged:
    watchexec --exts rs --clear --restart 'just test-paged'

test-watch:
    watchexec --exts rs --clear --restart 'just test'

test-cov:
    cargo llvm-cov --lcov --output-path coverage.lcov 2>&1

test-cov-watch:
    watchexec --exts rs --clear --restart 'just test-cov'
