# Settings: the settings service and the Settings app

The **Settings** app (`user/gui-settings`, model and UI in
`libs/settingsview`) changes what the system can really do. It reads and
changes values only through the **settings service** in init
(`user/init/src/settings/`, protocol `libs/settingsproto`), which the shell
uses too. It never touches files in `/system` and never calls the shell.

Owner page for: the `settingsproto` protocol, the settings service in init,
the Settings app. The look of the pages is in [Look and feel](appearance.md),
the choice cards and setting row components in [Components](components.md),
the `ELEVATE` administration action in
[Accounts](accounts.md#administering-the-computer).

## Overview

<svg viewBox="0 0 760 250" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="Settings path">
<defs><marker id="sn1" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto"><path class="arrow" d="M0,0 L10,5 L0,10 z"/></marker></defs>
<rect class="box" x="10" y="20" width="200" height="70" rx="6"/><text class="t b" x="110" y="45" text-anchor="middle">Settings app</text><text class="m" x="110" y="64" text-anchor="middle">session channel from init</text>
<rect class="box" x="10" y="110" width="200" height="70" rx="6"/><text class="t b" x="110" y="135" text-anchor="middle">shell (theme, ...)</text><text class="m" x="110" y="154" text-anchor="middle">channel via powerproto Settings</text>
<path class="ln" d="M210 55 L288 85" marker-end="url(#sn1)"/><path class="ln" d="M210 145 L288 115" marker-end="url(#sn1)"/>
<text class="m" x="222" y="72">list get set watch</text>
<rect class="acc" x="290" y="60" width="200" height="80" rx="6"/><text class="t b" x="390" y="85" text-anchor="middle">init: settings service</text><text class="m" x="390" y="104" text-anchor="middle">keys, rights per key,</text><text class="m" x="390" y="120" text-anchor="middle">ELEVATE for system keys</text>
<path class="ln" d="M490 100 L568 100" marker-end="url(#sn1)"/>
<rect class="ok" x="570" y="60" width="180" height="80" rx="6"/><text class="t b" x="660" y="85" text-anchor="middle">init modules</text><text class="m" x="660" y="104" text-anchor="middle">appearance (appearance.rs),</text><text class="m" x="660" y="120" text-anchor="middle">compositor, files</text>
<path class="ln" d="M570 130 L492 130" marker-end="url(#sn1)"/><text class="m" x="500" y="150">changed (bar, shell)</text>
</svg>

## The settingsproto protocol

Described in `libs/settingsproto/settingsproto.idl` ([IDL](idl.md),
framing `legacy tagged`); the message code and the message table on the
Czech page are generated **[implemented]** (host
`cargo test -p settingsproto`, golden vectors).

| Request | Reply | Meaning |
|---|---|---|
| `list` (1) `start` | `keys` (101) a page of up to 16 keys, `more` | keys: name, label, scope (user, system), whether writable, value kind (`bool`, `int` with bounds and step, `text` with a byte limit, `choice` with options) |
| `get` (2) key | `value` (102) | the value |
| `set` (3) key, value | `stored` (103) with the **actually stored** value | a change |
| `watch` (4) | `watching` (104), then `changed` (110) key, value | changes, whoever made them (bar, shell, another window) |

- **Replies in request order** (legacy framing has no request numbers).
  A system `set` waits for the administration dialog; further requests
  of the same client wait in a queue behind it, other clients are not
  blocked.
- `list` is paged (16 keys per message, `more`) so the largest message
  fits the 64 KiB channel limit.
- Errors (`error_message` 199): `unknown_key`, `bad_value` (other kind,
  out of bounds or options), `read_only`, `refused` (the administrator
  refused); system `abi` errors only when the service itself fails. Never
  a silent success.

## The service in init

- **The channel belongs to a session.** Only the Settings app (at launch,
  `gui::launch_app`) and the session's shell (`powerproto::Request::Settings`)
  get it; other apps do not **[implemented]**.
- **The service enforces rights**, not the client: a user key applies to
  the channel's session user, a system key always goes through the
  `ELEVATE` administration action for this session (a system dialog with
  confirmation). The action runs on a thread and the reply comes after it;
  the client's further requests wait behind it **[implemented]** (host
  `settingsview::replies_pair_in_order_behind_pending_system_set`).
- **One path:** changes from the bar (`launcher` channel), the shell and
  the app go through the same init functions and watchers get `changed`
  **[verified in QEMU]** (test `gui: compd: Nastaveni: motiv pres sluzbu
  nastaveni, ucinek a zmena odjinud`).

### Keys

| Key | Scope | Kind | Where the value lives |
|---|---|---|---|
| `appearance.scheme` | user | `auto`, `light`, `dark` | `/system/config/vzhled/<uid>.toml` (init), compositor |
| `appearance.contrast` | user | yes/no | same |
| `appearance.reduce_motion` | user | yes/no | same |
| `appearance.large_targets` | user | yes/no (Larger click targets: the smallest window target `size.hit_min_touch` instead of `size.hit_min_fine`, the compositor sends windows a new context) | same |
| `appearance.system.*` | system (`ELEVATE APPEARANCE_SYSTEM`) | same | `/system/config/vzhled/system.toml` (login screen) |
| `keyboard.layout` | system (`ELEVATE SYSTEM_SETTING`) | a layout from `keymap::LayoutId` (`cz`, `us`) | `/system/config/system.toml` (`klavesnice`, the first is the main one, the others are switched with left Alt + left Shift); applied to `inputd` at once |

## The Settings app

- A separate process, a single instance, a system app (the "Systém" badge).
  The launcher, the Settings icon in the launcher footer and the "Nastavení
  vzhledu" button in the Look panel start it; panel buttons open the
  matching page with the `settings.show` action (`page`)
  **[verified in QEMU]** (start; the panel button host
  `settings_button_opens_settings_page`).
- The categories on the left are only those for which the service has keys.
  Options without a service behind them are not shown; the exception is a
  row the design explicitly has and a user would look for (the screen reader
  as "not yet").
- Values always come from the service: after a change the window shows the
  stored value, changes from elsewhere arrive as events
  **[verified in QEMU]**.
- Pages: **Look** (theme: cards Time of day, Light, Dark with a preview;
  the system font as information) and **Accessibility** (high contrast,
  reduce motion, the screen reader "not yet"; Controls: larger click
  targets) **[implemented]** (host `cargo test -p settingsview`), larger
  targets from the switch to larger window rows **[verified in QEMU]**
  (test `gui: compd: Nastaveni: motiv pres sluzbu nastaveni ...`).
- **Devices** (D2): Sound (master volume and mute, output, input),
  Keyboard (the layout for the whole computer via an administration
  action), Storage (the system disk, removable media with Eject). Design
  [nastaveni.html#dev](../../design/nastaveni.html), screenshots
  `design/snimky/nastaveni/zarizeni-{svetly,tmavy}.png` **[designed]**.
- More pages in batches: Accounts, Network and About, Security
  **[designed]**.

## Shell

`theme` goes through the settings service (keys `appearance.*`, with
`--system` `appearance.system.*`) **[implemented]**; the former
`powerproto::Request::Appearance` is gone (the operation number is not
reused).
