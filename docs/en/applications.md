# Applications

The owner page for **applications and their manifests**: where they come
from, how the system finds them (launcher, the "open a path" service,
terminal commands) and how they start in a user session. The long-term
design of packages, updates and uninstalling is in the
[architecture](architecture.md#applications-install-update-uninstall-proposal).
Network permissions from the manifest are described by the
[firewall](firewall.md), finding a program for `std::process` by
[Rust std](rust-std.md#command-registry-and-application-installation).

## Where applications come from

| Source | Where | Manifest | Status |
|---|---|---|---|
| system image | initfs (`gui::DESKTOP_APPS`, services, tools) | `<program>.manifest.toml` in initfs | **[verified in QEMU]** |
| applications from disk | `/apps/<id>/` on the system FS | `/apps/<id>/app.manifest.toml` | **[verified in QEMU]** x86_64 and aarch64 (suite `gui`) |
| a program from a file | any path with the execute right | `<path>.manifest.toml` next to the program | **[verified in QEMU]** (Wine, `std procesy`) |
| external program (`--extra`) | initfs, built outside the repository (browser) | `<program>.manifest.toml` in initfs | **[implemented]** ([Rust std](rust-std.md#external-programs-in-the-image---extra)) |
| package (signed archive) | — | in the package | **[designed]** |

## Applications from disk

**[verified in QEMU]** x86_64 and aarch64 (test `aplikace z disku:
registr (jen system), launchd, spusteni s oknem`, suite `gui`).

One application = one directory `/apps/<id>/` with the manifest
`app.manifest.toml`:

```toml
[app]
id = "org.magnumopus.diskprobe"   # = directory name
name = "Sonda z disku"
program = "bin/gui-probe"         # relative to the directory, no ..
args = ["okno"]                    # arguments when started from the launcher

[limits]
memory = "32M"

[[command]]                        # terminal command (launchd registry)
name = "diskprobe"
```

- **Registry** (`user/init/src/appdisk.rs`): init walks `/apps` with its
  FS session. It accepts an application only when:
  - the directory, the manifest and every part of the program path
    belong to the system (owner 0) and are not links,
  - `app.id` is the directory name,
  - `app.program` is a relative path without `..`.

  init logs a rejected application together with the reason.
- **Who uses the registry:**
  - launchd (control message `apps`): `[[command]]` commands and finding
    a program by application id;
  - the launcher in the bar (list of applications);
  - the "open a path" service (`[open]` associations).
- **Starting** (`appdisk::launch`) goes through launchd with the session
  job and the user's FS session, so the program is read with the user's
  rights. The application gets:
  - a window session with the identity from the manifest (role Gui); the
    trust badge never shows "System", only initfs applications can;
  - sound per `[audio]`;
  - the network narrowed by the manifest with the application identity
    (role Net).

  The end of the session ends the application.
- ⚠️ **Limitation:** there are no package signatures yet (the launch
  gate is **[designed]**). Trust comes from the file owner: only the
  system (installer, `xtask`) writes to `/apps`. ACL grants are not
  checked yet, only the owner.
- The registry is loaded when the GUI starts. Reloading after
  installation and when `/apps` changes (watching the FS journal) is
  **[designed]**.

## Opening files with applications from disk

An application from disk can open files as a program argument
(`[[run]]`, see [type associations](file-manager.md#opening-files-and-type-associations))
**[verified in QEMU]** x86_64 (Wine and `.exe`, suite `wine`).

## Finding a program by name

A program name is resolved **only by launchd** (operations `LOOKUP` and
`LAUNCH`, `launchproto::Source`). Order:

1. `[[command]]` from initfs, then from applications from disk (with the
   same name the first registration wins),
2. the id of an application from disk (its `[app] program`, source
   `Source::App`),
3. `/system/bin/<name>` in the caller's FS session,
4. a program in initfs.

The launcher, "open a path" and starting from the shell all use this one
registry.

## Hidden helper processes

**[implemented]** (host test `cargo test -p manifest`).

`[app] hidden = true` in the manifest: the program is not in the launcher
or the palette (the launcher does not get it and init does not start it
by id), launchd still starts it by name. For helper processes an
application starts itself (the browser's content and network processes).
It applies to applications from disk and to external programs from
`--extra`; desktop applications from initfs are in the fixed list
`gui::DESKTOP_APPS`. System services with a manifest (`netd`, `sshd`,
`mediad`, ...) have `hidden = true` too: they are not terminal commands
(shell highlighting and completion, launchd `LIST`). The network of a helper process follows its manifest
([Rust std](rust-std.md#child-network-by-manifest)).

## Tests

- Host: `cargo test -p manifest -p launchproto` (`[app] program`/`args`,
  encoding of the application list and `Source::App`).
- QEMU, suite `gui`:
  - `gui-probe` is copied from initfs to `/apps/org.magnumopus.diskprobe`;
  - three fakes do not get into the registry (a manifest with a foreign
    owner, a different id, a program outside the directory);
  - `LOOKUP` finds the application by id and by command;
  - starting with role Gui opens a window;
  - the launcher list contains the application.
