# ADR 0001: Peer Application Crates and Shared Device Layer

- **Status**: Accepted
- **Date**: 2026-11-05

## Context

Previously, `lfd-stationd` hosted both the daemon runtime (UHID relay, lifecycle supervisor, IPC server, LCD upload) and all shared hardware/OS abstractions (`hid`, `sysfs`, `discovery`, `arbitration`, `transport`, `shared_device`, `blob_write`, `usbfs`, `mode`, `led`, `rumble`, `sleep`, `install`). As a result:

1. `lfd-stationctl` and `lfd-station-web` both depended directly on `lfd-stationd`, inverting the dependency graph and pulling daemon internals into peer applications.
2. IPC messages were parsed and serialized ad-hoc via a hand-rolled `lfd_stationd::json::Json` tree, duplicating schema assumptions across `lfd-stationd`, `lfd-stationctl`, and `lfd-station-web`.
3. Multi-parcel config-slot transactions (790 B/840 B config blobs, 500 B LED blobs, flash save, slot switching, slot listing) lived inside `lfd-stationctl/src/config/device.rs`, making them unavailable to the daemon and Web UI without duplication.
4. `lfd-station-web` needed a studio-grade local visual asset without violating the offline, zero-external-URL security invariant.

## Decision

### 1. Peer Application Crate Graph

```text
  lfd-stationd          lfd-stationctl          lfd-station-web
  (daemon + relay)      (CLI tool)              (axum Web UI)
        \                   /                         |
         v                 v                          |
        lfd-station-device                            |
        (hid/sysfs/usbfs/transport/config_slot/...)   |
                  \                                   /
                   v                                 v
                   lfd-station-protocol
                   (wire codecs + typed ipc)
```

- **`lfd-station-protocol`**: Pure wire codecs and typed `ipc` (`Request`, `Response`, payload structs, `socket_path()`, `client_round_trip()`). Zero hardware/OS I/O beyond Unix socket client round-trip.
- **`lfd-station-device`**: Shared hardware/OS boundary and device transaction layer (`hid`, `sysfs`, `discovery`, `arbitration`, `transport`, `shared_device`, `blob_write`, `usbfs`, `mode`, `led`, `rumble`, `sleep`, `install`, `config_slot`, and udev/systemd assets). Depends only on `lfd-station-protocol` and `libc`.
- **`lfd-stationd`**, **`lfd-stationctl`**, **`lfd-station-web`**: Peer application crates. `lfd-stationctl` and `lfd-station-web` no longer depend on `lfd-stationd`.

### 2. Typed `lfd-station-protocol::ipc`

Replace `lfd_stationd::json::Json` with `serde`-derived `Request` and `Response` types in `lfd-station-protocol::ipc`, preserving 100% wire-JSON compatibility with all 9 existing daemon commands while adding profile management verbs (`config_list`, `config_use`, `config_title`, `config_save`, `config_reset`).

### 3. Option B Embedded Local Asset (`/assets/apex4-studio.webp`)

`lfd-station-web` embeds `assets/apex4-studio.webp` via `include_bytes!` and serves it at `GET /assets/apex4-studio.webp` with `Content-Type: image/webp` and `Cache-Control: public, max-age=3600`. `tests/page.rs` continues to forbid `http://`, `https://`, and `<link`, while permitting local `/assets/` `src=` references.

### 4. Phasing (M1–M3)

- **M1**: Domain docs, typed `lfd-station-protocol::ipc`, `lfd-station-device` extraction + `usbfs`/`transport`/`config_slot` hardening, `lfd-stationd` concurrency/race fixes + profile IPC, `lfd-stationctl`/`lfd-station-web` dependency cleanup + new API/asset routes.
- **M2**: Web UI overhaul (`page.html`) leveraging `/api/profiles*`, `/api/info`, and `/assets/apex4-studio.webp`.
- **M3**: Real-hardware verification pass recorded in `docs/verified.md`.

## Consequences

- Zero circular dependencies; `lfd-station-web` compiles cleanly without `libc` or device drivers.
- Hardware safety fixes (`USBDEVFS_DISCARDURB` + reap on URB timeout, `command.is_empty()` guard, strict multiple-of-10 blob write validation, atomic `UploadCell::try_begin`, per-connection IPC threads with `device_lock`) apply uniformly across all peer applications.
