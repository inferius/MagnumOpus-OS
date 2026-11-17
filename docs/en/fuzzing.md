# Fuzzing parsers of foreign data

Input from foreign hands (a flash drive, the network, a downloaded program,
a font from a package) is read by code that must not crash: a panic, an
endless loop or running out of memory in the media process or in a service
library is a bug, even when nothing is overwritten. Fuzz targets feed these
parsers with randomly mutated input (libFuzzer through cargo-fuzz)
**[implemented]**. The goal is not full coverage, but that no input crashes.

## Running

```
cargo xtask fuzz --list
cargo xtask fuzz volfs-fat --time 600
cargo xtask fuzz all --time 600
cargo xtask fuzz volfs-ntfs --repro target/fuzz/artifacts/volfs-ntfs/crash-...
```

- It runs in WSL (`WINE_WSL_DISTRO`, default Ubuntu) with Rust nightly and
  cargo-fuzz 0.13; xtask only prepares the seeds and runs `cargo fuzz run`.
- Seeds (a small corpus from our formatters and test images) are written by
  xtask to `target/fuzz/seeds/<target>` (`xtask/src/fuzz/seeds.rs`).
- The growing corpus and the build are in WSL (`~/fuzz-corpus/<target>`,
  `~/fuzz-target`), not in the repository.
- Findings: `target/fuzz/artifacts/<target>/`, log
  `target/fuzz/<target>.log`. The summary prints the number of runs,
  coverage and corpus; a finding of this run fails the command.
- Limits: one allocation at most `malloc_mb` from the registry (64 MiB for
  the media process, whose job has 16 MiB, with room for libFuzzer), input
  at most `max_len`, one run at most 10 s.
- Every target is a bin in a separate workspace `<crate>/fuzz` (not in the
  main one; vendored crates with fixes through `[patch.crates-io]` as in the
  main one).

## When something is found

1. `--repro <file>` confirms the crash, `cargo fuzz tmin` shrinks it.
2. Fix at the root (for a vendored crate its copy in `third_party/crates`
   with a `MagnumOpus:` marker).
3. A host regression test with the minimized input (for volfs
   `user/volfs/src/tests_fuzz.rs`).
4. Run the target again for at least 10 minutes.

## Targets and results

Measured: WSL Ubuntu on a Windows host, 10 minutes per target, revision
`83386dcb`.

| Target | What | Runs in 10 min (`83386dcb`) | Findings |
|---|---|---|---|
| `volfs-fat` | FAT12/16/32 from a flash drive (fatfs under volfs), reading the tree and writing | 38,901 | none |
| `volfs-exfat` | exFAT (own implementation), reading and writing | 113,221 | none |
| `volfs-ntfs` | NTFS read only (the ntfs crate under volfs) | 15,861 after the fix | 2 fixed (below) |
| `fs-mount` | our FS from a foreign disk: mount, tree, check, write with commit | 381,854 | none |
| `httpc-h1` | HTTP/1.1 response (headers, chunked, body length) | 5,111,964 | none |
| `httpc-h2` | HTTP/2 response (frames, HPACK, windows) | 10,800,114 | none |
| `httpc-hpack` | HPACK and Huffman decoder | 6,764,210 | none |
| `tls-x509` | X.509 certificate and free DER (revocation check) | 31,993,477 after the fix | 1 fixed (below) |
| `tls-crl` | CRL from the network | 90,777,268 after the fix | the same bug as `tls-x509` |
| `tls-ocsp` | OCSP response | 24,641,471 | none |
| `gfx-png` | PNG image including deflate | 1,512,950 | none |
| `font` | TTF/OTF font: tables, kerning, outlines, rasterization | 282,072 | none |
| `elf` | ELF program and library: segments, dynamic section, relocations, symbols | 10,730,321 | none |
| `initfs` | initfs image | 102,238,973 | none |
| `manifest` | application manifest | 10,771,455 | none |
| `ssh-*`, `update-*` | earlier targets (sshd, SFTP, keys, updates) | in the registry, not run this time | - |

Findings in the `ntfs` 0.4.0 crate (vendored into
`third_party/crates/ntfs-0.4.0`, `THIRD-PARTY.md`), both a **crash of the
media process** (`panic = abort`):

- Every I/O error inside a structure being read (a short medium, a
  reference past the end of the disk, a bad sector) ended in
  `unreachable!` (binrw error conversion). An empty medium was enough.
- An index entry shorter than its header: out-of-bounds read; with length
  0 an endless loop.

The earlier test `ntfs_damaged_does_not_hang` hid the panics with
`catch_unwind`; that does not work in the system (programs have
`panic = abort`), the test no longer uses it.

Finding in `libs/tls/src/x509.rs` (`time`): a certificate or CRL time with
a multi-byte UTF-8 character in place of a digit - slicing the string by
bytes panicked, so a modified certificate or CRL from the network **crashed
the TLS client** (download, browser). Fix: only ASCII digits before
slicing; regression `libs/tls/src/tests/fuzz.rs` with the fuzzer inputs in
`libs/tls/testdata/fuzz/`.

## Where there is no fuzzing yet and why

| Parser | State | What is needed |
|---|---|---|
| PE loader, imports and relocations (`.exe` by double click) | the code is C in Wine (`ntdll`), not Rust | a C harness against the Wine sources in WSL, or our own PE header check in Rust before launch (launchd, the "open path" service) - that could be fuzzed and would reject damaged files before Wine loads them **[designed]** |
| icons and images from PE | we do not read them (Files shows an icon by extension) | a target together with reading PE resources once it exists |
| WOFF | not read (TTF/OTF only) | - |
| TLS records and handshake | rustls (fuzzed upstream); ours is the revocation check (`tls-x509`, `tls-crl`, `tls-ocsp`) | - |
| BMP (previews in Files) | `libs/filesview` pulls in GUI libraries | move `bmp_info`/`bmp_pixels` into a small image library next to `gfx::png` |
