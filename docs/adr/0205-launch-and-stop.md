# ADR 0205: launch and stop of the program

Status: accepted, 2026-12-21

## Decision
- The launch file lives in the directory of the profile, which is private and locked for one program. It is deleted when its token is used, after 60 seconds at most, and at the stop. The next launch deletes what a crash left.
- The browser is opened with the `open` crate. It gives only the path of the file, never the address.
- Enter in the terminal opens the interface again with a new token. Without this, a closed tab would need a restart of the program.
- A stop (Ctrl+C, SIGTERM, SIGHUP, or their Windows equivalents) closes the pages, then locks the vault. Each step has a time limit.

## Limits
- A browser installed as a Snap or Flatpak package can refuse a file in a hidden directory. `--no-open` shows the address instead, and the terminal says so.
- The Windows and macOS code is type-checked. It has not run on these systems.
