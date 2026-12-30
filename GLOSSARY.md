# Glossary (`linux-flydigi-station`)

Single-context vocabulary for the Flydigi Apex 4 Linux support suite (`lfd-stationd`, `lfd-stationctl`, `lfd-station-web`, `lfd-station-device`, `lfd-station-protocol`, `lfd-station-screen`).

## Domain Terms

- **DInput mode (`04b4:2412`)**: The controller's full-featured four-interface USB HID mode. Exposes the vendor command/input channel, gyro/IMU telemetry, back paddles, LED/macro/keymap/ForceAdapt/profile blobs, and relay input.
- **XInput mode (`045e:028e`)**: Generic Xbox 360 pad emulation (`xpad`). Single USB interface used for universal plug-and-play compatibility and for LCD screen uploads via `usbfs` (`ep5` OUT / `ep1` IN). Does not expose vendor config/gyro features.
- **Vendor channel**: HID interface #2 on `04b4:2412` (usage page `0xFFA0`), carrying `0x04` vendor input reports (sticks, triggers, buttons, paddles, IMU) and `0x05` command frames + byte-15/payload-echo replies.
- **CommandTransport**: The shared device-command boundary (`transact`, `wait_reply`, `send`, `drain_pending`, `transact_payload_echo`) implemented by both `HidrawTransport` (CLI direct) and `SharedVendorTransport` (daemon time-shared handle).
- **Parcel / Blob**: Multi-packet configuration payloads transferred over `0x05` commands (`config` blob = 790 B / 79 parcels for v3.0 or 840 B / 84 parcels for v3.1; `LED` blob = 500 B / 50 parcels).
- **Profile / Slot (`0..=7`)**: On-device configuration slots (`0..=3` gamepad slots, `4..=7` Nintendo Switch slots). Each slot has a 790 B/840 B config blob (including UTF-16LE title at `770..789`) and a 500 B LED blob.
- **Active slot cursor (`05 EB A0`)**: Hardware cursor that tracks the *last-read* slot rather than the user's active slot once any slot blob is read. Enumerating slots must query `05 EB A0` first and re-apply `05 50 05 <slot>` afterward.
- **Flash save (`05 50 02` → `05 50 03`)**: Two-step persistence of RAM config/LED writes into controller flash memory, incrementing the big-endian `dataVersion` random ID. Unsaved writes are lost on power cycle.
- **Arbitration (`DeviceClaim`)**: Advisory `flock` lock file preventing `lfd-stationd` and `lfd-stationctl` from concurrently opening raw hidraw nodes.
- **UHID Relay**: `lfd-stationd` pipeline translating vendor `0x04` input + calibrated IMU into a virtual Sony DualSense Edge (`/dev/uhid`), and forwarding host rumble back to `05 0F`.
- **usbfs**: Direct Linux `/dev/bus/usb/BBB/DDD` ioctl interface (`detach_kernel_driver`, `claim_interface`, interrupt URB submit/discard/reap) used to drive `045e:028e` during LCD upload and `A5 17` mode-switch back to DInput.

## Architecture & Design Terms

- **module**: A cohesive unit of code (crate or Rust module) with a clear boundary between what callers rely on and how it is realized internally.
- **interface**: The public contract exposed by a module (types, traits, IPC schemas, functions, and documented invariants) that callers couple to.
- **implementation**: The internal realization behind an interface (protocol framing, URB ioctls, blob parcel loops, thread synchronization) that can evolve without breaking callers.
- **depth**: A module's value-to-complexity ratio: a *deep* module hides substantial protocol, concurrency, or OS-boundary complexity behind a small, stable interface.
- **seam**: An explicit boundary (e.g., `CommandTransport`, `UsbFs`, `HidrawSource`, `DaemonSocket`, `UhidBackend`) where real hardware/OS implementations and deterministic test fakes are swapped cleanly.
- **adapter**: A thin translation layer bridging two interfaces (e.g., `lfd-station-web` HTTP routes adapting browser JSON to daemon IPC; `lfd-stationctl` CLI formatting adapting `config_slot` results to terminal output).
- **leverage**: Putting shared invariants, bug fixes, and protocol logic in one canonical layer (such as `lfd-station-protocol::ipc` and `lfd-station-device::config_slot`) so every peer application benefits simultaneously.
- **locality**: Keeping related state, validation, and lifecycle cleanup together (e.g., URB discard+reap inside `SysfsUsbDevice::transfer`, atomic upload state transition inside `UploadCell::try_begin`, per-connection worker threads with `device_lock` inside `DaemonIpc`).
