# IDL: protocol description language

**[implemented]** generator for `framing legacy tagged` **[verified in QEMU]** (testctl, x86_64 and aarch64); other framings **[designed]**. One source of truth for protocols between processes: an
`.idl` file describes methods, messages, types, limits, handles and
evolution rules; a generator in xtask produces Rust code, a documentation
page, round-trip tests, golden vectors and a fuzz target. The detailed
design is the Czech page [IDL: jazyk popisu protokolů](../cs/idl.md);
this page is a summary (the full English version will be generated at
release time).

## Overview

| What | Where |
|---|---|
| source | `libs/<proto>/<proto>.idl` |
| generated code | `libs/<proto>/src/idl.rs` (committed, never edited by hand) |
| generated docs section | in the protocol's owner page between `<!-- idl:<proto> -->` markers |
| golden vectors | `libs/<proto>/vectors/*.bin` |
| fuzz target | `fuzz/<proto>/` (cargo-fuzz in WSL) |
| command | `cargo xtask idl`, `cargo xtask idl --check` (part of `cargo xtask test`) |

## Language

- `call` (request -> response | error), `oneway`, `event`; sides of the
  channel are declared (`side init; side systest;`).
- Types: fixed-width integers, `bool`, `str(max N)`, `bytes(max N)`,
  `list<T>(max N)` - **limits are mandatory**; `opt<T>`, `struct`,
  `enum`, `union`, `handle<kind, rights>`. The generator computes the
  largest message and fails above the channel limit (64 KiB, 64 handles).
- Evolution: `strict` / `flexible`, `unknown_method reply|close`,
  `since N` with a default value written in the `.idl`. Nested flexible
  structures carry a length, so in `framing legacy` only the message as a
  whole and enums may be flexible.
- Errors: `abi::Error` codes -1..-999, protocol-specific errors
  -1000..-1999.
- Framing: `legacy status|signed|tagged` (today's wire, byte-compatible
  conversion) and `v1` **[designed]** (header with request id, flags,
  deadline in monotonic ns since boot, cancel as a request).
- Handles: the count is always checked; kind and rights are checked with
  the [`HANDLE_INFO`](syscalls.md#handle_info) syscall.
- Decoding never panics and never allocates based on an unchecked number.

## Example: testctl

The first protocol is `testctl` (init <-> systest test channel), see the
Czech page for the full `.idl`.

## Sketch: guiproto window (language check only)

A sketch of the guiproto window protocol checks events, handles, versions
and large messages (the accessibility tree would exceed the channel limit
and the generator rejects it at build time).

## Plan

1. Design (approved).
2. Generator in xtask.
3. `testctl` in `.idl`, QEMU on both architectures.
4. `settingsproto`, then netproto v2 with `framing v1`.

## Key files

- `xtask/src/idl/` - lexer, parser, checks, generator **[implemented]**
- `libs/testctl/testctl.idl` - the first protocol **[verified in QEMU]**
