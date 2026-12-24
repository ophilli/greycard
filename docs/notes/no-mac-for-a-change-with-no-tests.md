# No Mac for a change with no tests

A pull request whose change reaches no test (`none()`,
`docs/notes/942-choosing-the-tests-from-the-diff.md`) skips the build
and the tests on every leg. The Mac leg runs no clippy either
(`docs/notes/864-the-macos-code-linted-from-linux.md`), so what is left
of it is `cargo fmt`, which the Linux leg runs too. On pull request 954
that took 48 seconds, after ten minutes waiting for one of the
account's five Macs.

On `none()` the Mac leg now runs on `ubuntu-24.04`. Anything else, a
selection that failed included, still gets a Mac.

- **It keeps the Mac's name.** `fmt, clippy, test (macos-15)` is a
  required check on master. Taken out of the matrix it would never
  report, and a docs-only pull request could not merge. The name says
  macOS over a Linux run; the runner's machine, printed near the top of
  the log, says which it was.
- **It does what the Mac leg did.** The disk clearing, the native
  libraries, and clippy went by the runner's system. They go by the
  matrix now, or the stand-in would install and lint what the Linux leg
  beside it already does.

This spares a Mac, not a job: the stand-in still counts toward the
account's twenty at once, which is what the comment guard waits behind
(#953).
Throwaway line.
