# System updates over the network (A/B, signed)

Stage Solid foundation, item 3. It follows the user's decision of 9 Nov
([System and updates](fs-v3-design.md#system-and-updates-agreed-2026-11-09),
step 1) with the change of 16 Nov: **signatures right away**, not just
SHA-256. **Design approved on 16 Nov** (all six decisions variant A, with
the conditions worked in below). Status marks are at the individual
parts.

Goal: on an installed system (QEMU today, a machine later) load a new
version without writing a USB stick. The `update` command downloads a
signed version from the development PC (`cargo xtask serve-update`) into
the inactive slot on the ESP; after a restart it is tried, and if it fails
to start three times, the loader returns to the previous slot.

> **Approved decisions** (variant A everywhere):
> 1. [where the attempt counter lives](#attempt-counter-and-slot-state) - a file on the ESP in two copies,
> 2. [who performs the update](#service-and-permissions) - a new service `updated`,
> 3. [ESP access](#esp-access-diskguard) - a view of only our ESP the system booted from,
> 4. [updating the loader](#the-network-update-does-not-change-the-loader) - the network update does not change the loader,
> 5. [version number](#version-number-and-rollback-protection) - the build time,
> 6. [when a boot counts as good](#who-confirms-the-boot-succeeded-and-when) - init after the core services start.

## Overview

<figure class="diagram">
<svg viewBox="0 0 760 250" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="Update flow">
<defs><marker id="ae1" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path class="arrow" d="M0,0 L10,5 L0,10 z"/></marker></defs>
<rect class="box" x="10" y="20" width="170" height="80" rx="6"/><text class="t b" x="95" y="44" text-anchor="middle">development PC</text><text class="m" x="95" y="64" text-anchor="middle">xtask serve-update</text><text class="m" x="95" y="82" text-anchor="middle">signed with a key off-repo</text>
<rect class="acc" x="250" y="20" width="210" height="80" rx="6"/><text class="t b" x="355" y="44" text-anchor="middle">updated (machine)</text><text class="m" x="355" y="64" text-anchor="middle">checks signature, version, hashes</text><text class="m" x="355" y="82" text-anchor="middle">writes the inactive slot</text>
<rect class="ok" x="530" y="20" width="220" height="80" rx="6"/><text class="t b" x="640" y="44" text-anchor="middle">ESP: slots A and B</text><text class="m" x="640" y="64" text-anchor="middle">state: try B, 3 attempts</text><text class="m" x="640" y="82" text-anchor="middle">(two copies of the state)</text>
<path class="ln" d="M180 60 L248 60" marker-end="url(#ae1)"/><text class="m" x="214" y="52" text-anchor="middle">HTTP</text>
<path class="ln" d="M460 60 L528 60" marker-end="url(#ae1)"/>
<rect class="warn" x="250" y="150" width="210" height="80" rx="6"/><text class="t b" x="355" y="174" text-anchor="middle">loader after restart</text><text class="m" x="355" y="194" text-anchor="middle">attempts - 1, start B</text><text class="m" x="355" y="212" text-anchor="middle">0 attempts = back to A</text>
<rect class="ok" x="530" y="150" width="220" height="80" rx="6"/><text class="t b" x="640" y="174" text-anchor="middle">init: boot succeeded</text><text class="m" x="640" y="194" text-anchor="middle">updated confirms B</text><text class="m" x="640" y="212" text-anchor="middle">B is active, min. version</text>
<path class="ln" d="M640 100 L640 120 L355 120 L355 148" marker-end="url(#ae1)"/><text class="m" x="500" y="114" text-anchor="middle">restart (user)</text>
<path class="ln" d="M460 190 L528 190" marker-end="url(#ae1)"/>
</svg>
<figcaption>An update: download and checks while running, the switch only by the loader at restart, the confirmation only by the running system.</figcaption>
</figure>

1. An administrator (administration role) runs `update`. It is an
   administration action: `ELEVATE` with a dialog (new action 7
   `SYSTEM_UPDATE`), the grant is checked by the `updated` service
   ([Accounts: administering the computer](accounts.md#administering-the-computer)).
2. `updated` downloads the signed manifest from the address in the
   settings, checks the signature, the architecture and the version, and
   only then downloads the files into the **inactive slot** and checks
   their hashes (SHA-256).
3. It writes "try the other slot, 3 attempts" into the slot state.
   Nothing else changes; the restart is up to the user (`update` asks,
   `reboot`).
4. At boot the loader decrements the attempts and starts the trial slot.
   When the attempts run out, it starts the previous slot and records the
   return.
5. The running system confirms the boot succeeded: the trial slot becomes
   active and its version the new minimum.

## ESP layout

The installer gives the ESP 1 GiB (`installplan::ESP_BYTES`, the user's
decision on 17 Nov; previously 512 MiB, such installations do not exist
outside tests). 8.3 names because of `libs/fatw`.

```text
EFI/BOOT/BOOTX64.EFI      zavadec (BOOTAA64.EFI na aarch64), jeden, ne ve slotech
os/boot.cfg               volby zavadece (nvram, vychozi system) - beze zmeny
os/stav0.cfg              stav slotu, kopie 0 (512 B)
os/stav1.cfg              stav slotu, kopie 1 (512 B)
os/a/kernel.elf           slot A: jadro
os/a/initfs.img           slot A: initfs
os/a/manifest             slot A: manifest verze (text), presne bajty, ktere byly podepsane
os/a/manifest.sig         slot A: podpis Ed25519 (64 B)
os/b/...                  slot B: totez
os/kernel.elf, os/initfs.img   stare rozlozeni (bez slotu): zavadec ho bere jako slot A bez manifestu
```

- **The copy of the manifest and signature in the slot** today serves
  only for listing (`update status`) and for rollback protection after
  the ESP is reinstalled. With Secure Boot the loader uses them to check
  the kernel and initfs ([Secure Boot follows](#secure-boot-follows)).
- ⚠️ **Space:** slot = kernel + initfs. The installed initfs (`instfs`,
  without the development profile) was 108-114 MiB together with the
  loader and kernel on 15 Nov (debug,
  [Installation speed](installation.md#installation-speed)), about a
  fifth of the room for a slot. But the initfs grows (FFmpeg, SDL, C++):
  **a slot holds at most 504 MiB** (`updateproto::limits::SLOT_BYTES`:
  half of the 1 GiB ESP without the loader, the state and a 16 MiB FAT
  reserve; previously 248 MiB with a 512 MiB ESP). `xtask serve-update`
  refuses a bigger version and `updated` refuses it already at the
  manifest (the sum of the files); above 80 % of the slot both warn. The
  fix for the growth comes with step 2 of the design (the system as a
  dataset, only a small initfs on the ESP).
- **`updated` checks the space before downloading:** the free space on
  the ESP after deleting the inactive slot must cover the sum of `size`
  in the manifest (+ rounding to clusters). Otherwise it refuses with
  "The update needs N MiB, the EFI partition has M MiB free (slot B). The
  system did not change." and deletes nothing.
- **`update status` warns** when a slot (kernel + initfs) takes more than
  80 % of the space left for a slot on the ESP (half the ESP without the
  loader and the state): "Slot A takes 85 % of the slot space; the next
  bigger version may not fit."

## Manifest and signature

The manifest is text (UTF-8, LF, TOML syntax like the other settings,
parser `libs/conf`). What is signed are the **exact bytes of the file**,
not parsed data - nothing is serialized again, so the signature cannot
depend on key order or whitespace.

```toml
format = 1
system = "MagnumOpus"
arch = "x86_64"              # aarch64; jina architektura = odmitnuto
version = 1763290000         # cislo verze u64, vzdy roste (ochrana proti navratu)
label = "0.1.0 cf963f2"      # jen pro cloveka (vypis, log)
key = "vyvoj-pc-2026-11"     # id klice, kterym je podepsany
min_loader = 2               # starsi zavadec sloty nezna -> odmitnuto
built = "2026-11-16T10:00:00Z"

[[file]]
name = "kernel.elf"
size = 4194304
sha256 = "9f2c..."            # 64 hex znaku

[[file]]
name = "initfs.img"
size = 118489088
sha256 = "41ab..."
```

- **Signature:** Ed25519 (`ed25519-dalek`, `verify_strict`; the library is
  already in `libs/tls`, `libs/ssh`, `libs/accountproto`). The signed
  message = `b"MagnumOpus aktualizace v1\0"` + the manifest bytes. The
  domain prefix prevents a signature from another use of the key from
  being usable here.
- **Input from the network:** parsing the manifest and signature uses no
  `unwrap` and no indexing over the data, has fixed limits (manifest at
  most 16 KiB, a line at most 512 B, at most 8 files, an 8.3 file name,
  `size` at most the ESP size) and a fuzz target `libs/updateproto/fuzz`
  (cargo-fuzz, modeled on `libs/ssh/fuzz`) that checks no input crashes.
- **Order of checks** (`updated`, a new library `libs/updateproto` with
  host tests): manifest size (at most 16 KiB) -> signature with the key
  named by `key` -> `format`, `system`, `arch` -> `version` > the highest
  known -> `min_loader` <= the running loader's version -> list of files
  (exactly `kernel.elf` and `initfs.img`, the size fits the free slot).
  Only then are the files downloaded; each is hashed while written and
  compared with `sha256`, and after writing it is read back from the ESP
  once more.
- **Unsigned, badly signed, a foreign key, another architecture, the same
  or an older version = refused** with the reason in the command's message
  and in the log; the inactive slot does not change.
- Transport is HTTP without TLS (local network, a development PC without
  a certificate). Integrity and origin come from the signature; the
  content of an update is not secret. ⚠️ On the way one can see which
  version the machine downloads. HTTPS via `libs/web` can be added without
  changing the format.

### Keys

- **The public keys are part of the system:** the file `update-keys` in
  the initfs (a list of `id` + 32 B public key). Verification always uses
  the keys of the **running** system, never a key from the new version.
- **The development key** is created by `cargo xtask update-key` outside
  the repository (`%APPDATA%\MagnumOpus\update-key` on Windows,
  `~/.config/magnumopus/update-key` elsewhere; the path can be overridden
  with the `MO_UPDATE_KEY` variable). The private key never gets into the
  repository or into an image; xtask puts only the public part into the
  initfs at build time. Without a key the build succeeds, but the system
  has no key and **refuses every update** (safe default).
- **Key rotation:** version N signed with the old key carries a new key
  list in its initfs (old + new). Version N+1 is signed with the new one;
  after it, N+2 can drop the old key from the list. A compromised key is
  dropped the same way (a version without it must be installed first). A
  machine that missed N needs a reinstall (acceptable today; later
  signatures by several keys).
- Each developer has their own key: an image built on one PC accepts
  updates only from the same PC. For a shared key (coordinator, CI) the
  same file via `MO_UPDATE_KEY` is enough.

### Version number and rollback protection

| Variant | `version` number | Against |
|---|---|---|
| **A (approved)** | build time in seconds (UTC) | depends on the PC clock; two PCs with different keys do not care, each has its own sequence |
| B | commit count (`git rev-list --count`) | a build with uncommitted changes has the same number, every fix would need a commit |
| C | a manual number in a file | gets forgotten |

- ⚠️ **What the rollback protection (version = build time) protects:** a
  rebuilt older commit gets a **higher** number. The protection therefore
  only prevents replaying an old signed package (an attacker on the
  network or on the server serves an older manifest), **not signing old
  code** - whoever has the key signs anything. This applies to the
  development mode; for a release the number becomes the release number.
- **The highest known version** is kept in two places: in the slot state
  on the ESP (`min_version`) and in `/system/update/stav.toml` (our FS,
  the directory belongs only to the `updated` service user, 904). The higher of them applies, so
  overwriting one place does not cancel the protection.
- The loader returning to the previous slot after failed boots is **not**
  a downgrade in the sense of the protection: the previous slot was
  confirmed and the minimum rises only when the new version is confirmed.
- A manual return to an older version: `update rollback` switches to the
  other slot only when it is confirmed and as new as the minimum (i.e.
  right after an update, before the minimum rose). Otherwise reinstall.

## Attempt counter and slot state

The slot state is written by **the loader** (on every boot of the trial
slot) and by **`updated`** (a new version, confirmation). It must work the
same on x86_64 and aarch64.

| Variant | Where | Against |
|---|---|---|
| **A (approved)** | a file on the ESP in two copies (`os/stav0.cfg`, `os/stav1.cfg`) | writing via UEFI Simple File System; the loader already writes `boot.cfg` this way |
| B | a UEFI variable (own vendor GUID) | an NVRAM write at every trial boot (wear, a full NVRAM can brick a board - hence today's `MIN_FREE` 16 KiB); the running system would need the UEFI runtime variable service, which the kernel lacks (and some aarch64 boards lack entirely) |
| C | both | double logic, the benefit only against overwriting the ESP, which nothing stops without Secure Boot anyway |

**Format of a state copy** (a fixed 512 B = one sector, text for
readability):

```text
gen = 17                  # roste s kazdym zapisem; plati platna kopie s vyssim gen
active = "a"              # potvrzeny slot
trial = "b"               # zkouseny slot, "" = zadny
tries = 2                 # zbyvajici pokusy zkouseneho slotu
min_version = 1763200000  # nejvyssi potvrzena verze
last = "navrat b"         # posledni udalost zavadece (log pri startu)
crc = 0x1a2b3c4d          # CRC32 vseho pred timto radkem; doplneno mezerami na 512 B
```

- A write always goes **into the older copy** (lower `gen` or invalid)
  with `gen + 1`. An interrupted write damages only the copy being
  written; the other is valid and one step older.
- **The installer creates the state files in advance at full size**
  (512 B, one cluster) and at run time they are **only overwritten in
  place**: the loader and `updated` write into the already allocated
  sector, never changing the length, the cluster or the directory entry.
  A power loss during a write thus damages only the data of one copy,
  never the FAT or the directory. The loader writes via UEFI `File::write`
  at position 0 with the same length (the firmware changes only data; it
  may update the modification date in the directory - so the test checks
  that **the size and the first cluster** do not change after a write),
  `updated` via a new `libs/fatw` function "overwrite file data in place"
  (writes only the file's sectors, directory and FAT unchanged). Neither
  the loader nor `updated` creates a missing state file (creating = a FAT
  and directory write); without it the update is refused ("ESP without
  slot state, reinstall").
- No valid copy (both damaged, old layout) = the loader starts slot A, or
  the old layout `os/kernel.elf` (today's installations).

### The loader's decision

<figure class="diagram">
<svg viewBox="0 0 760 230" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="Loader slot decision">
<defs><marker id="ae2" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path class="arrow" d="M0,0 L10,5 L0,10 z"/></marker></defs>
<rect class="box" x="10" y="80" width="150" height="60" rx="6"/><text class="t b" x="85" y="104" text-anchor="middle">valid state</text><text class="m" x="85" y="122" text-anchor="middle">(higher gen)</text>
<rect class="warn" x="230" y="20" width="230" height="70" rx="6"/><text class="t b" x="345" y="44" text-anchor="middle">trial and tries &gt; 0</text><text class="m" x="345" y="62" text-anchor="middle">tries - 1, write the state,</text><text class="m" x="345" y="78" text-anchor="middle">start the trial slot</text>
<rect class="warn" x="230" y="110" width="230" height="70" rx="6"/><text class="t b" x="345" y="134" text-anchor="middle">trial and tries = 0</text><text class="m" x="345" y="152" text-anchor="middle">trial = "", last = return,</text><text class="m" x="345" y="168" text-anchor="middle">start active</text>
<rect class="ok" x="530" y="80" width="220" height="60" rx="6"/><text class="t b" x="640" y="104" text-anchor="middle">no trial</text><text class="m" x="640" y="122" text-anchor="middle">start active</text>
<path class="ln" d="M160 100 L228 60" marker-end="url(#ae2)"/>
<path class="ln" d="M160 120 L228 140" marker-end="url(#ae2)"/>
<path class="ln" d="M160 110 C 300 200, 450 200, 528 120" marker-end="url(#ae2)"/>
<text class="m" x="10" y="215">A slot file missing or empty: the same as tries = 0 (no attempt is spent on a broken slot).</text>
</svg>
<figcaption>The loader decides only from the state on the ESP; it spends the attempt before handing control to the kernel.</figcaption>
</figure>

- **The attempt is decremented and written before jumping to the
  kernel** (the loader first writes `tries - 1`, only then loads the
  kernel and hands over control). A kernel crash, a hang or a power-off
  in the middle of booting thus always counts as a spent attempt.
- The loader tells the kernel in `BootInfo` (a new struct version, field
  `boot_slot`, `boot_flags::TRIAL`) which slot it started and whether it is
  a trial. Init logs it and `updated` confirms accordingly.
- Option **R** in the loader window (next to L and D): start the other
  confirmed slot once, without changing the state (rescue without a stick)
  **[designed]**.
- ⚠️ **A hang without a crash:** the attempt is already spent at boot,
  but a hung system does not restart by itself (we have no watchdog yet).
  The next attempt therefore happens when a person turns the machine off
  or resets it. In QEMU the test forces the restart itself.

## Who confirms "the boot succeeded" and when

| Variant | When | Against |
|---|---|---|
| **A (approved)** | init, once the core services run and none of them crashed for 30 s | does not catch an error that shows only after sign-in |
| B | after the first user sign-in | a machine without sign-ins (server, SSH) would never confirm |
| C | a fixed 60 s after the kernel starts | confirms even a system that just hangs without crashing |

**Core services** by profile:

- **with a GUI** (a normal computer): FS mounted, `accountd`, `netd`,
  **`compd` and the sign-in screen** (the compositor reports it has drawn
  it). A version where only the GUI crashes is not confirmed - the
  fallback console after a `compd` crash **does not count**.
- **server** (without a display or with `profil = "server"` in
  `system.toml`): FS, `accountd`, `netd`; without `compd`.

Init sends `updated` the event "boot healthy"; it writes `active = trial`,
`trial = ""`, `min_version = the slot's version` and the same into
`/system/update/stav.toml`. Implementation (`user/init/src/update.rs`,
`health`): every supervisor round checks the FS, `accountd` and `netd`
without restarts and, with a GUI, the compositor without restarts that
has already drawn a screen (status `presented > 0`, no boot splash);
`HEALTHY_FOR` = 30 s. Without a confirmation (the service
crashed, the system restarted) the attempt stays spent. In a test run (a
kernel with `qemu-test`) the supervisor does not run continuously: before
the tests init turns supervisor rounds with the same check
(`update::test_health`) until the boot is confirmed (at most 3x the
window + 30 s); only in a test run the window can be shortened with the
line `zdravi = <s>` in the `update-test` file in the initfs.

## Power loss at each step

| Step | Power loss in the middle | Result after boot |
|---|---|---|
| downloading the manifest, checking the signature | nothing written | the old system, `update` again |
| invalidating the inactive slot (state: slot B being written -> delete slot B files) | the state valid in one of the two copies | the old system; slot B invalid, never started |
| writing slot B files (FAT: data, then FAT, then directory) | a partial file or leaked space in the FAT | the old system; the next `update` deletes and rewrites slot B. `libs/fatw` gets file deletion, streaming writes (without the whole file in memory) and freeing leaked clusters (clusters in the FAT without a directory entry) for this **[designed]** |
| reading back, writing the manifest into the slot | slot B without a manifest = incomplete | the old system, the slot is not used |
| writing the state "try B, 3 attempts" | one copy damaged, the other valid | either the old state (A) or the new one (try B) - both are correct |
| restart, the loader decrements an attempt | same as above | the attempt spent or not; at worst one attempt fewer |
| booting B, confirmation | the state "trying B" stays | the next boot tries B again (remaining attempts) |
| confirmation written to the ESP, not to the FS | the minimum in the FS is lower | at the next boot `updated` aligns the minimum (the higher of both) |

The loader and kernel are complete in both slot A and B; no step
overwrites the file the system runs from, nor the loader.

## Service and permissions

| Variant | Who | Against |
|---|---|---|
| **A (approved)** | a new service `updated` | another process; but it gets only what it needs |
| B | extend `installd` | `installd` holds raw channels of whole disks (writes to the GPT), which is far too much for an update; it runs only on the live USB |
| C | init itself | init holds root rights; network and parsing data from the network do not belong in it |

`updated` (`user/updated`, manifest in the initfs) gets from init:

- **network:** a netd session with the `tcp` right only to the address and
  port from the settings (`[[network.connect]]` in the manifest; init
  fills in the address from `/system/config/aktualizace.toml` at start),
- **ESP:** a view of only our ESP the system booted from (below),
- **FS:** only `/system/update` (mounted as `/stav`, owned by the
  `updated` user 904; the highest known version) - it does not see other
  files. Init creates the directory and the traverse right on `/` and
  `/system` for 904 at every boot right after the FS (`update::prepare`,
  like for logd), not only when the service starts: the permissions of the
  root are thus the same whether updates run or not; init reads the settings `aktualizace.toml` and sends them to the
  service in the start message,
- **the `grants` channel** to the accounts service (checking the grant of
  the `SYSTEM_UPDATE` action),
- a channel from init (the `update` command from the shell, the "boot
  healthy" event).

Settings `/system/config/aktualizace.toml` (changed by an administrator via
[`system write`](accounts.md#system-files)):

```toml
zapnuto = false                      # vychozi vypnuto
server = "http://192.168.1.20:8740"  # vyvojove PC
```

With `zapnuto = false` init does not start `updated` (`update` reports
"updates are turned off") - except for a trial boot: then it starts it
without network only to confirm the boot. Changing the address without
restarting the service: the request `server <url>` (the network still
allows only the host and port from the start).

### ESP access (diskguard)

The normal system cannot write to the ESP ([diskguard](disks.md#risk-and-foreign-disk-protection)).

| Variant | How | Against |
|---|---|---|
| **A (approved)** | a new view kind `Kind::BootEsp`: the disk driver offers a writable view **only of the partition with the ESP type, the name `MagnumOpus EFI` and the unique partition GUID the loader booted from** (the loader passes the GUID in `BootInfo`, it reads it from `LoadedImageDevicePath`, the HD node) | a new `BootInfo` field and a rule in `diskguard` (host tests) |
| B | reuse the installer's raw channel | the whole disk including the GPT; `installd` takes the raw channels, and only once |
| C | mount the ESP as a FS via a FAT service | there is no writing FAT service yet; general ESP access for several processes is more than needed |

The diskguard rule: a foreign ESP (Windows) **never**; our ESP on another
disk (a second installation) also not - only the one the system runs
from. Only init gets the view and passes it only to `updated`.
Implementation: the disk driver offers a view of each of our ESPs on a
disk with our partition (`diskguard::boot_esp`, message `block-bootesp
<sector> <partition GUID hex> <model>`); init keeps only the one with the
GUID from the loader (`BOOT_SLOT`) and closes the other channels.

**Limitation: a boot disk on `virtio-blk`** **[implemented]**: the
`virtio-blk` driver (one channel from the device manager) does not offer
the `block-bootesp` view; only NVMe, AHCI and USB offer it. On a QEMU
`virtio-blk` virtual disk `updated` therefore has no ESP and `update` as
well as `update status` end with a clear error ("updates work only from
an NVMe, SATA (AHCI) or USB boot disk; on virtio-blk ... the driver does
not offer the ESP view", code `IO_ERROR` in the shell); verified by boot 7
of the test `--only aktualizace`. Real machines boot from NVMe, AHCI or
USB.

### The network update does not change the loader

| Variant | How | Against |
|---|---|---|
| **A (approved)** | the update changes only the kernel and initfs; the loader is outside the slots and a new loader comes with a reinstall (or a later separate step) | a loader change = reinstall; `min_loader` prevents an incompatible combination |
| B | two loaders and two `Boot####` entries (A/B for the loader too) | the firmware picks by `BootOrder`, an NVRAM write at every update, the fallback path `EFI/BOOT` holds only one file |
| C | overwrite the loader in place | a power loss during the write = the machine does not boot; cannot be fixed without a stick |

The loader is small and changes rarely; its bug is the only one A/B cannot
fix. So the update does not change it at all. **A loader fix is possible
only by reinstalling or by hand** (overwrite `EFI/BOOT/BOOTX64.EFI` from a
stick). Variant **B (two loaders and two `Boot####` entries) is the way
once Secure Boot exists**: the signed loader will then be updated just
like the slots and the firmware picks by `BootOrder`.

## Commands

On the machine (shell, English names like the other commands):

| Command | What it does |
|---|---|
| `update` | checks the server, shows the version and size, after confirmation (administration action, dialog) downloads and prepares; asks about a restart |
| `update status` | active and trial slot, versions and labels of both slots, remaining attempts, the loader's last event, the highest known version |
| `update rollback` | switch to the other slot at the next boot (only a confirmed slot with version >= minimum; administration action) |

On the development PC:

| Command | What it does |
|---|---|
| `cargo xtask update-key` | creates the development key outside the repository (once), prints the path and id |
| `cargo xtask serve-update [--arch ...] [--release] [--port 8740]` | builds the system **without the development profile** (like `instfs`, without developer mode), prepares the `manifest`, signature and files and serves them over HTTP on all interfaces; prints the address for `aktualizace.toml`. Checks the slot size |

Paths on the server: `/<arch>/manifest`, `/<arch>/manifest.sig`,
`/<arch>/kernel.elf`, `/<arch>/initfs.img`. The server only reads from the
directory `target/update/<arch>`; it serves nothing else.

## Relation to the installer

- `installd` writes the slot layout: the system into slot A (`os/a/...`),
  the state `active = "a"`, `min_version` from the live USB's manifest. The
  manifest and signature are made when the USB image is built, the same
  way as for `serve-update` (`xtask usb`).
- Installing from an image without a key: a system without keys, it
  refuses updates.
- Old installations (`os/kernel.elf` without slots, a loader without
  slots): `min_loader` refuses them -> reinstall. There are no
  installations on a real machine yet.
- The post-install check (`verify`) also checks the manifest signature in
  slot A with the key from the installed initfs.

## Secure Boot follows

Not in scope; the design does not get in its way:

1. The loader gets signed (own keys in `db`, or shim) and gets a built-in
   update public key (the same list as `update-keys`).
2. Before starting a slot it checks **the manifest and signature stored
   in the slot** and the kernel and initfs hashes against the manifest -
   the same data `updated` checks today. It does not start an unsigned
   slot.
3. The loader takes over rollback protection (`min_version` in NVRAM with
   a boot-services-only attribute the system cannot overwrite), because
   the state on the ESP can be overwritten.
4. The slot state on the ESP stays unauthenticated; it only influences the
   choice between two signed slots.

## Tests

**On the host:** `cargo test -p updateproto` (manifest parsing, signature:
valid, bad, foreign key, a changed byte, without the domain prefix;
version; sizes and space; slot state: two copies, a damaged copy, `gen`
overflow, CRC, the loader's decision and the return after 3 attempts;
init <-> `updated` messages), fuzz targets `libs/updateproto/fuzz`
(manifest, state), `cargo test -p fatw` (overwriting in place changes
neither the size, the cluster, the FAT nor the directory - only 512 B of
data change; deleting, streaming write and read, freeing leaked
clusters), `cargo test -p diskguard` (`boot_esp`: only our ESP on a disk
with our partition, neither a foreign ESP nor two of ours), `cargo test
-p accountproto` (`SYSTEM_UPDATE` parameters), `cargo test -p abi`
(`SlotInfo`), `cargo test -p xtask update::` (key, the server serves only
package files).

**In QEMU end to end** **[verified in QEMU]** (`cargo xtask test --only
aktualizace`, `xtask/src/updatetest.rs` and the suite `aktualizace` in
`user/init/src/tests/update.rs`; also runs in the full suite): an NVMe
boot disk as after an installation (GPT with our 1 GiB ESP: the loader,
slot A = version 1 with a signed manifest, both state files; our partition
with the FS), a temporary key only for the run, a helper server with the
packages `good` (version 2), `broken` (version 3: the initfs has the
`echo` program in place of `accountd`, so the account service does not
come up, and a 10 s health window), `badsig`, `old` and `badhash`.

1. Boot 1 (slot A): a forged signature and the same version are refused
   already at the check (no dialog); a correctly signed manifest with a
   changed file is refused by the hash after the dialog and the state does
   not change. Version 2 is installed **with the shell command** (termd
   and `shsess` with a user session, the power channel as from init into
   `power::request_from_shell`): `update status` (active slot a, no
   dialog), `update` with a cancelled administration dialog (the
   `SYSTEM_UPDATE` action not performed, error `CANCELED`, state
   unchanged), `update` with the administrator's password (the test plays
   the compositor) writes slot B, state "trying b, 3 attempts".
2. Boot 2: the loader starts slot B as a trial (`BOOT_SLOT`, the version 2
   marker in the initfs); init **confirms the boot by itself** by service
   health (`update::health`) after the default 30 s window, the test calls
   nothing and checks only the result (confirmed, not before 30 s, state
   "active slot b"). Then the broken version 3 is written into slot A.
3. Boots 3-5: version 3 starts but `accountd` does not come up: init does
   **not** confirm the boot (the suite `aktualizace` checks it), each boot
   spends an attempt.
4. Boot 6: the loader started slot B again, state "return b".
5. Boot 7: the same disk on `virtio-blk`: `status` reports a clear error
   (see [ESP access](#esp-access-diskguard)). xtask then reads the state
   from the ESP on the host (active b, "return b", state files still
   512 B).

Test limits: the health branch with a GUI (the compositor with a drawn
screen) is not exercised by the test run without a display. The boot disk
of boots 1-6 is NVMe because `virtio-blk` does not offer the ESP view.

## Risks

- ⚠️ **The key on the development PC:** whoever steals it (malware on the
  PC, a backup of the folder) signs an update the machine accepts. The key
  is outside the repository but unencrypted on disk. Stronger protection
  (a key with a password, a FIDO2 security key) **[designed]** later.
- ⚠️ **Without Secure Boot the ESP can be overwritten from another
  system** (a stick, a second OS on the same disk): the signed manifest
  protects only the path via the network and `updated`, not physical
  access to the disk. The slot state and the rollback protection on the
  ESP can be overwritten by hand.
- ⚠️ **HTTP without TLS:** an attacker on the network cannot forge content
  (signature), but can block the update or see which version the machine
  wants.
- ⚠️ **A hang without a crash** does not spend an attempt without a reset
  (no watchdog).
- ⚠️ **A bug in the loader** cannot be fixed by A/B (the loader is not in
  the slots).
- ⚠️ **Service data:** returning a slot does not return settings and data
  that the new version already rewrote into a new format (solved only by
  step 2 of the FS design,
  [trial boot including service data](fs-v3-design.md#other-features)).
- The initfs size vs. the ESP (see [ESP layout](#esp-layout)).

## Status

| Part | Status |
|---|---|
| this design | approved on 16 Nov |
| manifest, signature, keys, slot state and the loader's decision (`libs/updateproto`) | **[implemented]**, host tests (`cargo test -p updateproto`), fuzz targets `libs/updateproto/fuzz` |
| `xtask update-key`, `update-keys` in the initfs, the package and server `xtask serve-update` (`xtask/src/update.rs`) | **[implemented]**, host tests (`cargo test -p xtask update::`) |
| slots and state on the ESP, loader (`loader/src/slots.rs`, `BootInfo` 6, `BOOT_SLOT`) | **[verified in QEMU]** (`--only aktualizace`, x86_64 and aarch64); option R **[designed]** |
| `updated`, `BootEsp` view in diskguard, the `SYSTEM_UPDATE` action | **[verified in QEMU]** (`--only aktualizace`) |
| the `update` command (shell: `status`, cancelled and allowed `SYSTEM_UPDATE` action) | **[verified in QEMU]** (`--only aktualizace`, boot 1) |
| boot confirmation by service health (`update::health`, default 30 s window), no confirmation with a broken core service | **[verified in QEMU]** (`--only aktualizace`, boots 2-5); the GUI branch **[implemented]** |
| a boot disk on `virtio-blk`: updates do not work, a clear error | **[implemented]** limitation, the message **[verified in QEMU]** (boot 7) |
| installer with slots (slot A, manifest from `xtask usb`, state files) | **[verified in QEMU]** (`--only instalace` x86_64 and aarch64, `--only instalace-gui` x86_64): the first boot of the installed system from slot A (loader and init), on the host the state "active a, nothing on trial, installation", with an update key the signed slot A manifest verified with the keys from the installed initfs and the highest version = the slot A version |
| test `--only aktualizace` | **[verified in QEMU]** (x86_64 and aarch64) |
