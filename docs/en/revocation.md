# Hard revocation of permissions

Design **[designed]** (stage Solid foundation, item 5). Goal: when the
system or the user takes something away from an application (an FS session,
network, windows, audio, a permission), it stops working **immediately and
for everything the application already holds**: open handles, shared
memory and mapped files. Today revocation only affects new requests.

> ⚠ **Risks (explicitly):**
>
> - Data the application has already **read or copied** into its own
>   memory cannot be taken back. No design can do that; revocation only
>   stops further access.
> - An application touching a revoked **mapped file** gets a page fault
>   (as today when a dataset is deleted). Without its own handler it ends.
>   This is the same as on Linux (`SIGBUS` after a file is truncated) and
>   Windows (`EXCEPTION_IN_PAGE_ERROR` after a network drive goes away),
>   not a new class of crashes.
> - A kernel change: a new object and three syscalls (83-85, reserved), a new error code and exception reason. The public API
>   is done only when verified on both x86_64 and aarch64.

## Current state

| What | How it is revoked today | What the application keeps |
|---|---|---|
| FS session | `fsproto` `REVOKE` only removes a mount from the session (`user/fsd/src/main.rs`) | open file handles, mapped file windows (shared between sessions) |
| network | `revoke <identity>` in netd closes the socket and session channels of the identity | nothing (sockets are netd channels) |
| windows (role `Gui`) | leases at the supervisor and `revoke <app>` in the compositor | its own buffer VMOs (harmless, its own memory) |
| audio (role `Audio`) | leases and `revoke` in audiod | a handle **with full rights** to the ring VMO and its mapping (a dead ring) |
| application permission (`permissions`) | accountd deletes the stored decision | live sessions do not learn about it (audiod keeps `granted` until the session ends) |
| leases | `Supervisor::revoke_leases` (derived ones too) | nothing |

The paths for windows, audio, network and leases exist **only in tests**
today (`#[cfg(feature = "tests")]` in init). The gap for files is described
in [File system](file-system.md#files-as-memory).

Kernel facts: a channel can be revoked (the service closes its end, the
client gets `PEER_CLOSED`). A **memory** handle (VMO) the service gave the
client cannot be taken back: the kernel keeps no list of holders and only a
physical object can be revoked (`VMO_REVOKE`, drivers). Shrinking a window
(`VMO_SET_SIZE` to 0) hits all sessions at once, because the window is
shared.

## What exactly is revoked

1. **An FS session**, whole or one mount: further requests `ACCESS_DENIED`,
   open file and directory handles of the session are invalid (`REVOKED`),
   mapped file windows of the session are unmapped.
2. **A network session** (identity): sockets and derived sessions closed
   (as today), now also in production builds.
3. **Window** and **audio** sessions: windows disappear, the audio ring is
   unmapped from the client and its handle is invalid.
4. **Leases** (roles for children): as today, now in production.
5. **An application permission** (microphone, camera, ...): deleting the
   decision reaches live sessions (accountd tells the service, which
   narrows or closes the session).
6. **A whole application** (removal, blocking, user logout): all of the
   above, then the job ends if the application does not stop (escalation).

Not revoked: a one-shot `ELEVATE` grant (valid once and short-lived),
memory the application created itself.

## Variants

### A (recommended): a kernel revoker for shared memory, channels by the service

<figure class="diagram">
<svg viewBox="0 0 760 230" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="Revoker">
<defs><marker id="rv1" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path class="arrow" d="M0,0 L10,5 L0,10 z"/></marker></defs>
<rect class="acc" x="10" y="20" width="170" height="70" rx="6"/><text class="t b" x="95" y="45" text-anchor="middle">service (fsd)</text><text class="m" x="95" y="64" text-anchor="middle">revoker per session</text><text class="m" x="95" y="80" text-anchor="middle">file window (VMO)</text>
<path class="ln" d="M180 55 L278 55" marker-end="url(#rv1)"/>
<text class="m" x="186" y="47">VMO_ALIAS</text>
<rect class="box" x="280" y="20" width="190" height="70" rx="6"/><text class="t b" x="375" y="45" text-anchor="middle">window alias</text><text class="m" x="375" y="64" text-anchor="middle">same pages, own rights</text><text class="m" x="375" y="80" text-anchor="middle">list of mapping processes</text>
<path class="ln" d="M470 55 L568 55" marker-end="url(#rv1)"/>
<text class="m" x="476" y="47">handle</text>
<rect class="box" x="570" y="20" width="180" height="70" rx="6"/><text class="t b" x="660" y="45" text-anchor="middle">application</text><text class="m" x="660" y="64" text-anchor="middle">maps the alias</text><text class="m" x="660" y="80" text-anchor="middle">other sessions: other alias</text>
<path class="ln dash" d="M95 90 L95 140 L375 140 L375 92" marker-end="url(#rv1)"/>
<text class="m" x="110" y="132">REVOKER_REVOKE (or closing all handles) = revoking all aliases of the session</text>
<text class="m" x="10" y="175">After revocation: the alias mapping disappears in all processes (access = REVOKED fault), handle operations = REVOKED error.</text>
<text class="m" x="10" y="195">The window itself and aliases of other sessions stay. Channels are revoked by the service closing its end (as today).</text>
</svg>
<figcaption>Revoker: the service gives memory to a client only through an alias bound to the session's revoker.</figcaption>
</figure>

- **A new kernel object `Revoker`**, typically one per client session.
  The service creates it, **init** holds a duplicate (so that it survives
  a service crash, see [Service crash](#service-crash-and-revocation)).
  Revocation is **explicit** (`REVOKER_REVOKE`, right `REVOKE`); closing
  all handles revokes too (safe default: nobody holds it = nothing is
  valid).
- **`VMO_ALIAS(vmo, revoker, rights) -> handle`**: a new memory object over
  **the same pages** as `vmo` (not a copy, shared mapping keeps working),
  with at most the given rights. Like a physical object today, the alias
  records the processes that map it (`register_mapper`). On revocation the
  kernel uses the existing `VMO_REVOKE` path: it unmaps the alias in all
  processes (`unmap_vmo`, TLB shootdown) and sets `revoked`.
- An alias cannot be pinned for DMA (`VMO_PHYS_ADDR` = `ACCESS_DENIED`), so
  revocation never meets a device writing into its pages.
- **A handle to a revoked alias:** every operation returns the new code
  `REVOKED`. The check is only in alias operations (one flag read), common
  objects do not change.
- **Access through an old mapping:** a page fault with the new reason
  `Report::reason = REVOKED` (next to `BEYOND_END`).
- **Channels** (FS session, sockets, windows, audio) are revoked as today:
  the service closes its end, the client gets `PEER_CLOSED`. No new code is
  needed; std and cstd turn it into a clear error (below).

Cost on the common path: **none**. The handle table, `VM_MAP`, page faults
and channels do not change; only aliases have the mapper list and the flag.
Revocation itself costs one TLB shootdown per process that mapped the alias.

### B: services only, no kernel change

The service gives every session its own copy of the window (`VMO_CLONE`)
and revokes it by shrinking it to 0. Channels as in A.

- Plus: no kernel change.
- Minus: **a shared writable mapping stops being shared** (the clone has
  its own pages): two processes with the same file would not see each
  other, writes would have to be merged. Unusable for files; enough for the
  audio ring.
- Minus: double memory when reading large files.

### C: only ending the application

Revocation = `JOB_KILL` of the application job (exists).

- Plus: simple, nothing stays.
- Minus: the application has no chance to save its work or report an
  error; revoking one permission (microphone) would kill the whole
  application. Suitable only as escalation in A.

**Recommendation:** A with C as escalation (an application that does not
end within the configured time, only when the whole application is
revoked).

## Service crash and revocation

A service crash must not revoke the clients' memory: FS sessions and open
handles survive an fsd crash today (session recipe, `REOPEN`), and so do
mapped windows (the kernel keeps the pages, the client has a window
handle). Therefore:

- The session revoker is **also held by init** as `Kept` with the session
  recipe (the same pattern as the render node provider or the volfs channel
  end): when creating a session, the service sends a duplicate to init
  with the recipe. init has only the `REVOKE` right (it cannot create
  aliases), the service `BIND | REVOKE`.
- **Service restart:** the new instance gets a duplicate of the revoker
  from init when the session is recovered (the same path as leases and
  `ADOPT`) and keeps using it for new aliases. Old aliases stay valid: the
  client has them mapped, the pages belong to the original window.
- **Mappings the new instance does not take over** (a window the new fsd
  does not know): they stay as today until `munmap` or the end of the
  session; writes into them do not reach the file (today's limit of fsd
  recovery, unchanged). When the session is not recovered after the
  restart (the recipe is gone, the user logged out meanwhile) within the
  orphan period (30 s, the same as fsd orphan cleanup), init revokes the
  revoker explicitly.
- **Revocation:** `REVOKER_REVOKE(handle)` (syscall 85, right `REVOKE`)
  revokes immediately regardless of other holders. Closing the last handle
  revokes too (both the service and init are gone = nobody can serve the
  session).

## The alias and the rest of memory management

An alias is a memory object with a reference to the **original**, a range,
maximum rights and a revoker. It has no pages of its own.

| Operation | Behaviour |
|---|---|
| a page fault through the alias | goes to the original (the same page lookup and commitment as for the original, demand pages too; fsd windows are filled by the service today, there is no kernel pager yet - when there is, an alias fault uses it the same way) |
| `VMO_CLONE` of an alias (`MAP_PRIVATE`) | allowed, **the clone is bound to the same revoker**; on revocation it is unmapped and its private (CoW) pages are freed. Otherwise the clone would be a hole (untouched pages point to frames of the original) |
| `VMO_SET_SIZE`, `VMO_SEAL` through an alias | `ACCESS_DENIED` (an alias has neither `RESIZE` nor `SEAL`); the size is driven by the original and the alias follows it: shrinking the original also unmaps alias mappings (the original keeps a list of its aliases) |
| `VMO_DIRTY` | only the original (service); an alias has no right for it. Write tracking also unmaps alias mappings. This also removes today's risk "a client steals dirty pages from fsd" |
| an alias of an alias | `NOT_SUPPORTED` (not needed in v1; revocation chains would make the check more expensive) |
| passing an alias handle to another process | the binding is on the **object**, not the handle: the alias stays bound and is revoked for the new holder too **(confirmed)** |
| `VM_PROTECT`, W^X | unchanged; the maximum rights of a mapping = the alias rights. An alias cannot be sealed, so running code from it follows the rules for unsealed memory (JIT only) |
| `PROCESS_MEMORY` (Wine) | reads another address space under its lock; a revoked mapping no longer exists = the same error as an unmapped address |
| a futex on an alias page | futexes are keyed by the address in the process; revocation wakes waiters in the mapping range in every mapping process and `FUTEX(WAIT)` returns `REVOKED` |
| `VMO_PHYS_ADDR` (DMA) | `ACCESS_DENIED`: an alias cannot be pinned |
| a kernel syscall reading or writing alias memory | the copy (`copy_from_user`, `copy_to_user`, `with_user_range`) runs **under the address space lock** through the direct map of the page; unmapping needs the same lock for writing. So the copy completes fully, or starts only after revocation and fails. A channel message is assembled in a kernel buffer and queued only when complete; reading a message removes it only after a successful copy |

## Races and cost

Locks and order (the same as today's `VMO_REVOKE` of physical objects):

1. **Revocation:** under the alias lock it sets `revoked` and takes the
   list of mapping processes; it releases the alias lock. Then for each
   process: address space lock (write) -> remove mappings -> TLB shootdown
   -> wake futexes in the range.
2. **`VM_MAP` of an alias:** address space lock (write) -> alias lock ->
   `register_mapper` (after `revoked` = `REVOKED`) -> insert the mapping.
   Order address space -> alias; revocation never holds both at once, so
   there is no deadlock. A mapping registered before revocation is in its
   list (it gets unmapped), one after it is not registered at all.
3. **A page fault on another CPU:** address space lock (read) -> find the
   mapping -> for an alias read `revoked` -> insert the PTE -> release.
   Revocation sets `revoked` before it takes the lock for writing; a fault
   that inserts a PTE can only do so before unmapping, which then removes
   that PTE. A fault after the flag is set gets the `REVOKED` exception. So
   no mapping can appear after revocation.

**Measurements (delivered with the implementation):** a microbenchmark in
the kernel self-tests, 10,000 iterations of `VM_MAP` + `VM_UNMAP` of a
common object, faults of fresh pages and a channel message round trip;
before and after the change, x86_64 and aarch64, QEMU TCG and WHPX on
x86_64, with a revision and conditions. Target: a difference within the
measurement spread (3 %). The common path does not change: aliases have
their own object type and the `revoked` check is only in their branches.

## What happens to ... (variant A)

| What the application holds | After revocation |
|---|---|
| FS session channel, socket, window, audio session | `PEER_CLOSED` on the next operation; a `wait` wakes up |
| file handle in the FS session | `REVOKED` (fsd drops the session's handles, not only when the channel closes) |
| mapped file (window alias) | pages disappear; read and write = `REVOKED` fault; unsaved changes in the mapping are lost, written ones (`msync`, `VMO_DIRTY`) stay |
| audio ring (alias) | unmapped; audiod no longer writes into it |
| a window buffer the application created | stays its own (it is its memory) |
| an operation in progress in the service | completes or ends with `REVOKED`; the client no longer gets the reply (the channel is closed) |
| a syscall in progress on the alias (e.g. a copy into a channel) | completes fully or returns `REVOKED`; never halfway (the mapper lock) |

Order in the service: (1) stop accepting the session's requests, (2) close
the session's revoker (memory), (3) drop the session's state (handles,
locks), (4) close the channel. So the client never sees a valid channel
with revoked memory or the other way round.

## Who enforces what

- **The kernel:** memory (alias, mappings, `REVOKED`). It cannot be done
  without the kernel, because the handles and mappings are in the client's
  tables.
- **Services** (fsd, netd, compositor, audiod): session state and channels.
- **init** holds the session revokers (they survive a service crash) and drives revocation of a whole application or session (today's
  test-only `revoke` paths for windows, audio and network move to
  production) and the escalation.
- **accountd** tells the services that hold a decision when a permission
  changes (the `permissions` channel), instead of "valid until the session
  ends".

## Behaviour for the application

| Environment | Handle / channel | Mapped memory |
|---|---|---|
| libos, Rust without std | `Error::Revoked` / `PeerClosed` | fault, `libos::exception` (class `Bus`) |
| std | `io::Error` with `ErrorKind::PermissionDenied` and the text "access revoked"; `PEER_CLOSED` as today `BrokenPipe` | `SIGBUS` (the default handler ends the process, as today after a dataset is deleted) |
| C (`cstd`) | `errno = EACCES` | `SIGBUS` with `si_code = BUS_ADRERR` |
| Wine | `STATUS_ACCESS_DENIED` / `ERROR_ACCESS_DENIED` | `EXCEPTION_IN_PAGE_ERROR` (as after a network drive goes away) |

The shell and system windows report the revocation in Czech; the
application does not crash where it is an operation error.

## Syscalls and numbers (reserved by the coordinator)

| Number | Name | Description |
|---|---|---|
| 83 | `REVOKER_CREATE` | `() -> handle` a new revoker (rights `BIND`, `REVOKE`, `DUPLICATE`, `TRANSFER`) |
| 84 | `VMO_ALIAS` | `(vmo, revoker, rights) -> handle` a memory alias bound to the revoker (right `BIND` on the revoker) |
| 85 | `REVOKER_REVOKE` | `(revoker)` explicit revocation (right `REVOKE`) |

Reserved by the coordinator; written against `COUNT` after merging
`HANDLE_INFO` (82) from the Scheduler branch. Error code `REVOKED = -41`,
`exception::reason::REVOKED = 2`.

## Tests (both architectures)

- **Kernel (self-tests):** the alias shares pages with the original;
  closing the revoker unmaps the alias in two processes; access = fault
  with reason `REVOKED`; a handle operation = `REVOKED`; the original and an
  alias of another revoker keep working; `VMO_PHYS_ADDR` on an alias =
  `ACCESS_DENIED`; a page fault racing with revocation (loop on two CPUs).
- **Performance:** a microbenchmark of `VM_MAP` and faults of a common VMO
  before and after the change (numbers with a revision), target unchanged.
- **Userspace (QEMU):** FS (an open file -> `REVOKED`, a mapped file ->
  `SIGBUS` in a std and a C program, a second session with the same file
  keeps working), network (socket -> error), windows and audio (the window
  disappears, the ring is unmapped), permissions (microphone taken away at
  run time), escalation (an application that does not end is ended), Wine
  (`ERROR_ACCESS_DENIED`, `EXCEPTION_IN_PAGE_ERROR`); all with `--repeat`.

## Plan

0. **Without the kernel** **[verified in QEMU]**: production revocation
   paths for windows, audio, network and leases with tests in the
   production path; the audiod ring handle with only the rights it needs
   (ring `BASIC | READ | WRITE | MAP`, event `BASIC | SIGNAL`). Described
   in [Step 0](#step-0-the-revocation-service-in-init).
1. Kernel: `Revoker`, `VMO_ALIAS`, `REVOKER_REVOKE`, `REVOKED`, self-tests
   and measurements on both architectures.
2. fsd: a revoker per session, file windows only through an alias, session
   `REVOKE` drops the handles.
3. audiod (the ring through an alias), init holds the session revokers
   (`Kept`) and recovers them after a service restart.
4. accountd: telling services about permission changes.
5. std, cstd, Wine: error and fault translation.

Found while designing: audiod gives the client a ring handle with full
rights (`duplicate(None)`); fixed in step 0.

## Step 0: the revocation service in init

**[verified in QEMU]** (no kernel change). One service
`user/init/src/revoke.rs` takes network, windows and sound away from an app
in a user session. All callers go through it:

| Caller | Path | Permission |
|---|---|---|
| the command `app revoke <app> [net\|gui\|audio\|all] [--session N]` | `powerproto` `APP_REVOKE` (18), the list `app` = `APP_LIST` (19) | own session without a question, another session the administration action `APP_REVOKE` (10) |
| Settings (GUI thread, batch D3) | the settings service in init calls `revoke::run` and `revoke::apps` directly | own session only |
| logout, end of a remote session | `revoke::session_ended` | system |
| `permissions revoke` (microphone) | `revoke::permission_revoked` | the session's user |

- **Session in the identity:** revocation applies to one user session only.
  The session is carried by the network (`Restriction::scope`), the window
  (`ConnectInfo::session`) and audio (`Recipe::session`); `*` = all apps of
  the session, only with a session.
- **Protected:** system services from initfs (`revoke::PROTECTED`: init,
  fsd, compd, netd, audiod, accountd, launchd, ...) cannot be revoked
  (`ACCESS_DENIED`).
- **Leases** are held by the supervisor, so its round performs the request
  (a queue, woken through a channel); threads only enqueue it.
- **Escalation:** with `all` the app is ended after **5 s** (the job of a
  program from the shell: launchd returns it to init with the `RETURN_JOB`
  flag; desktop apps: the app job). On logout everything is revoked at once
  and the session job ends after **1 s** (the person is leaving, the apps
  have no windows any more; a short period so that nothing keeps running
  long after logout).
- **Windows programs (Wine):** all programs of one prefix share the
  identity `org.winehq.wine` and the prefix server (`wineserver`, a
  process without a window). After `all` the windows disappear at once,
  the window program (driver `winemo.drv`) ends by itself once the
  compositor refuses to restore its connection, and after 5 s the whole
  app job ends including the prefix server. After revoking only the
  network (`net`) the prefix server keeps running with the revoked
  network: all programs of the prefix are without network until they end
  and the server starts again (Winsock reports `WSAECONNRESET`)
  **[verified in QEMU]**.
- **Audit:** every revocation (also a refused one) goes to the log: who, to
  whom, what, how many leases, windows, audio sessions and network
  channels.

Tests (production path, not `feature = "tests"`): `ucty: tvrde odvolani
aplikace (app revoke)` (list, protected service, another session, a running
program ended after the period), `ucty: tvrde odvolani v cizi relaci
(ELEVATE APP_REVOKE)` (an administrator revokes an app in Bob's session:
the dialog shows the app, the user and what is taken away; cancelling
changes nothing, confirming revokes only in Bob's session), `sit: odvolani
v jedne relaci uzivatele`, `role Gui: odvolani identity zavre okna i potomkum` (suite `gui`),
`sdl: role Audio - odvolani zvuku zastavi potomka` and `sdl: zvuk - ...
odvolani` (microphone), `wine: tvrde odvolani bezici aplikace` (the `wine` suite only
with the Wine disk, `--wine`; not run yet).
