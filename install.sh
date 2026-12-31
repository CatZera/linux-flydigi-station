#!/usr/bin/env bash
set -euo pipefail

readonly REPO="CatZera/linux-flydigi-station"
readonly PKG_NAME="linux-flydigi-station"
readonly BINS=(lfd-stationd lfd-stationctl lfd-station-web)
readonly UDEV_RULE_NAME="72-lfd-stationd.rules"
readonly SERVICE_NAME="lfd-stationd.service"
readonly HIDE_CONF_NAME="lfd-stationd-hide.conf"

TMP_DIR=""

cleanup() {
  if [[ -n "${TMP_DIR}" && -d "${TMP_DIR}" ]]; then
    rm -rf "${TMP_DIR}"
  fi
}

die() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

info() {
  printf '==> %s\n' "$*"
}

warn() {
  printf 'warning: %s\n' "$*" >&2
}

usage() {
  cat <<EOF
Install or uninstall ${PKG_NAME} (${REPO}) on Linux.

Installs:
  - bin/lfd-stationd      (background relay daemon)
  - bin/lfd-stationctl    (CLI control & config tool)
  - bin/lfd-station-web   (local web console on 127.0.0.1:19830)
  - hicolor app icons & MIT license

Usage:
  install.sh [options]

Options:
  --version <tag>   Install a specific GitHub Release tag (e.g. v0.1.0 or 0.1.0).
                    Defaults to the latest GitHub Release, or builds from main if none exists yet.
  --from-source     Force building from source (requires cargo / Rust >= 1.85, 2024 edition).
  --prefix <dir>    Install prefix (default: \$HOME/.local).
  --system          Install system-wide to /usr/local (uses sudo if needed).
  --setup-system    Also install /etc/udev/rules.d/${UDEV_RULE_NAME}, reload/trigger udev,
                    load uhid + /etc/modules-load.d/uhid.conf, and enable --now ${SERVICE_NAME}.
                    Prompts sudo only for the root steps.
  --uninstall       Stop/disable ${SERVICE_NAME}, remove installed binaries/icons/license
                    from the selected prefix, and remove user systemd/env files.
  -h, --help        Show this help message and exit.

Examples:
  curl -fsSL https://raw.githubusercontent.com/${REPO}/main/install.sh | bash
  curl -fsSL https://raw.githubusercontent.com/${REPO}/main/install.sh | bash -s -- --setup-system
  curl -fsSL https://raw.githubusercontent.com/${REPO}/main/install.sh | bash -s -- --from-source
  curl -fsSL https://raw.githubusercontent.com/${REPO}/main/install.sh | bash -s -- --uninstall
EOF
}

require_cmd() {
  local cmd
  for cmd in "$@"; do
    command -v "${cmd}" >/dev/null 2>&1 || die "required command not found: ${cmd}"
  done
}

run_priv() {
  local use_sudo="$1"
  shift
  if [[ "${use_sudo}" -eq 1 ]]; then
    require_cmd sudo
    sudo "$@"
  else
    "$@"
  fi
}

normalize_tag() {
  local raw="$1"
  [[ -n "${raw}" ]] || die "release version cannot be empty"
  if [[ "${raw}" != v* ]]; then
    raw="v${raw}"
  fi
  if [[ ! "${raw}" =~ ^v[0-9A-Za-z._-]+$ ]]; then
    die "invalid release tag '${raw}' (expected pattern: v<version>)"
  fi
  printf '%s\n' "${raw}"
}

resolve_latest_tag() {
  local api_url="https://api.github.com/repos/${REPO}/releases/latest"
  local response tag

  response="$(curl -fsSL -H "Accept: application/vnd.github+json" "${api_url}" 2>/dev/null || true)"
  [[ -n "${response}" ]] || return 1

  tag="$(printf '%s\n' "${response}" | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | sed -n '1p')"
  [[ -n "${tag}" ]] || return 1

  normalize_tag "${tag}"
}

needs_sudo() {
  local prefix="$1"
  local system_install="$2"

  if [[ "${EUID}" -eq 0 ]]; then
    printf '0\n'
    return
  fi

  if [[ "${system_install}" -eq 1 ]]; then
    printf '1\n'
    return
  fi

  if [[ -e "${prefix}" && ! -w "${prefix}" ]]; then
    printf '1\n'
    return
  fi

  if [[ ! -e "${prefix}" ]]; then
    local parent_dir
    parent_dir="$(dirname "${prefix}")"
    if [[ -e "${parent_dir}" && ! -w "${parent_dir}" ]]; then
      printf '1\n'
      return
    fi
  fi

  printf '0\n'
}

xdg_config_home() {
  if [[ -n "${XDG_CONFIG_HOME:-}" && "${XDG_CONFIG_HOME}" == /* ]]; then
    printf '%s\n' "${XDG_CONFIG_HOME}"
  else
    printf '%s/.config\n' "${HOME}"
  fi
}

xdg_data_home() {
  if [[ -n "${XDG_DATA_HOME:-}" && "${XDG_DATA_HOME}" == /* ]]; then
    printf '%s\n' "${XDG_DATA_HOME}"
  else
    printf '%s/.local/share\n' "${HOME}"
  fi
}

refresh_caches() {
  local prefix="$1"
  local use_sudo="$2"

  if command -v gtk-update-icon-cache >/dev/null 2>&1 && [[ -d "${prefix}/share/icons/hicolor" ]]; then
    run_priv "${use_sudo}" gtk-update-icon-cache -q -t -f "${prefix}/share/icons/hicolor" >/dev/null 2>&1 || true
  fi
}

check_rust_for_source() {
  if ! command -v cargo >/dev/null 2>&1; then
    die "cargo not found. Building from source requires Rust >= 1.85 (2024 edition). Install via: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
  fi

  if command -v rustc >/dev/null 2>&1; then
    local ver major minor
    ver="$(rustc --version 2>/dev/null | sed -n 's/^rustc \([0-9]*\)\.\([0-9]*\).*/\1.\2/p' | sed -n '1p')"
    if [[ -n "${ver}" ]]; then
      major="${ver%%.*}"
      minor="${ver#*.}"
      if [[ "${major}" -lt 1 || ( "${major}" -eq 1 && "${minor}" -lt 85 ) ]]; then
        die "detected rustc ${ver}, but ${PKG_NAME} uses Rust 2024 edition (requires >= 1.85). Run: rustup update stable"
      fi
    fi
  fi
}

download_and_extract_prebuilt() {
  local tag="$1"
  local stage_dir="$2"
  local archive="${PKG_NAME}-${tag}-x86_64-linux.tar.gz"
  local base_url="https://github.com/${REPO}/releases/download/${tag}"

  info "Downloading prebuilt ${PKG_NAME} (${tag})..."
  curl -fsSL -o "${TMP_DIR}/${archive}" "${base_url}/${archive}" \
    || die "failed to download ${base_url}/${archive}"
  curl -fsSL -o "${TMP_DIR}/SHA256SUMS" "${base_url}/SHA256SUMS" \
    || die "failed to download ${base_url}/SHA256SUMS"

  info "Verifying SHA-256 checksum..."
  (cd "${TMP_DIR}" && sha256sum -c SHA256SUMS) \
    || die "SHA-256 verification failed for ${archive}"

  mkdir -p "${stage_dir}"
  tar -xzf "${TMP_DIR}/${archive}" -C "${stage_dir}" \
    || die "failed to extract ${archive}"
}

build_from_source() {
  local tag="${1:-}"
  local stage_dir="$2"
  local src_url src_tar src_dir bin

  check_rust_for_source

  if [[ -n "${tag}" ]]; then
    src_url="https://github.com/${REPO}/archive/refs/tags/${tag}.tar.gz"
    info "Downloading source tarball for ${tag}..."
  else
    src_url="https://github.com/${REPO}/archive/refs/heads/main.tar.gz"
    info "Downloading source tarball from main branch..."
  fi

  src_tar="${TMP_DIR}/source.tar.gz"
  curl -fsSL -o "${src_tar}" "${src_url}" \
    || die "failed to download source archive: ${src_url}"

  mkdir -p "${TMP_DIR}/src"
  tar -xzf "${src_tar}" -C "${TMP_DIR}/src" \
    || die "failed to extract source archive"

  src_dir="$(find "${TMP_DIR}/src" -mindepth 1 -maxdepth 1 -type d | sed -n '1p')"
  [[ -n "${src_dir}" && -f "${src_dir}/Cargo.toml" ]] \
    || die "could not locate Cargo.toml inside extracted source archive"

  info "Building release binaries (this may take a couple of minutes)..."
  (cd "${src_dir}" && cargo build --release --locked --bins) \
    || die "cargo build failed"

  mkdir -p "${stage_dir}"
  for bin in "${BINS[@]}"; do
    install -Dm755 "${src_dir}/target/release/${bin}" "${stage_dir}/bin/${bin}"
  done
  install -Dm644 "${src_dir}/lfd-station-web/assets/favicon.svg" \
    "${stage_dir}/share/icons/hicolor/scalable/apps/lfd-station.svg"
  install -Dm644 "${src_dir}/lfd-station-web/assets/icon-192.png" \
    "${stage_dir}/share/icons/hicolor/192x192/apps/lfd-station.png"
  install -Dm644 "${src_dir}/LICENSE" \
    "${stage_dir}/share/licenses/${PKG_NAME}/LICENSE"
  if [[ -f "${src_dir}/lfd-station-device/assets/${UDEV_RULE_NAME}" ]]; then
    install -Dm644 "${src_dir}/lfd-station-device/assets/${UDEV_RULE_NAME}" \
      "${stage_dir}/share/lfd-stationd/${UDEV_RULE_NAME}"
  fi
}

setup_system_integration() {
  local rule_src="$1"
  local sys_sudo=0

  if [[ "${EUID}" -ne 0 ]]; then
    sys_sudo=1
  fi

  [[ -f "${rule_src}" ]] || die "udev rule file not found: ${rule_src}"

  info "Installing udev rule to /etc/udev/rules.d/${UDEV_RULE_NAME}..."
  run_priv "${sys_sudo}" install -Dm644 "${rule_src}" "/etc/udev/rules.d/${UDEV_RULE_NAME}"

  if command -v udevadm >/dev/null 2>&1; then
    info "Reloading and triggering udev rules..."
    run_priv "${sys_sudo}" udevadm control --reload || warn "udevadm control --reload failed"
    run_priv "${sys_sudo}" udevadm trigger --subsystem-match=input --subsystem-match=hidraw --subsystem-match=misc --subsystem-match=usb \
      || warn "udevadm trigger failed"
  else
    warn "udevadm not found; please reload udev rules manually"
  fi

  if command -v modprobe >/dev/null 2>&1; then
    info "Loading uhid kernel module and persisting /etc/modules-load.d/uhid.conf..."
    run_priv "${sys_sudo}" modprobe uhid || warn "modprobe uhid failed"
  else
    warn "modprobe not found; ensure kernel uhid support is enabled"
  fi
  run_priv "${sys_sudo}" mkdir -p /etc/modules-load.d
  printf 'uhid\n' | run_priv "${sys_sudo}" tee /etc/modules-load.d/uhid.conf >/dev/null

  if [[ "${EUID}" -ne 0 ]] && command -v systemctl >/dev/null 2>&1; then
    info "Enabling and starting user service ${SERVICE_NAME}..."
    if systemctl --user daemon-reload && systemctl --user enable --now "${SERVICE_NAME}"; then
      info "${SERVICE_NAME} is now enabled and started."
    else
      warn "could not start ${SERVICE_NAME} automatically (is systemd user session active?)"
    fi
  fi
}

do_uninstall() {
  local prefix="$1"
  local use_sudo="$2"
  local config_home data_home bin

  config_home="$(xdg_config_home)"
  data_home="$(xdg_data_home)"

  if [[ "${EUID}" -ne 0 ]] && command -v systemctl >/dev/null 2>&1; then
    systemctl --user disable --now "${SERVICE_NAME}" >/dev/null 2>&1 || true
  fi

  for bin in "${BINS[@]}"; do
    run_priv "${use_sudo}" rm -f "${prefix}/bin/${bin}"
  done

  run_priv "${use_sudo}" rm -f \
    "${prefix}/share/icons/hicolor/scalable/apps/lfd-station.svg" \
    "${prefix}/share/icons/hicolor/192x192/apps/lfd-station.png" \
    "${prefix}/share/licenses/${PKG_NAME}/LICENSE" \
    "${prefix}/share/lfd-stationd/${UDEV_RULE_NAME}"

  run_priv "${use_sudo}" rmdir "${prefix}/share/licenses/${PKG_NAME}" 2>/dev/null || true
  run_priv "${use_sudo}" rmdir "${prefix}/share/lfd-stationd" 2>/dev/null || true
  refresh_caches "${prefix}" "${use_sudo}"

  rm -f \
    "${config_home}/systemd/user/${SERVICE_NAME}" \
    "${config_home}/environment.d/${HIDE_CONF_NAME}" \
    "${data_home}/${UDEV_RULE_NAME}"

  if [[ "${EUID}" -ne 0 ]] && command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload >/dev/null 2>&1 || true
  fi

  printf 'Uninstalled %s from %s\n' "${PKG_NAME}" "${prefix}"
  printf 'Removed user service & environment files under %s (if present).\n' "${config_home}"
  if [[ -f "/etc/udev/rules.d/${UDEV_RULE_NAME}" || -f /etc/modules-load.d/uhid.conf ]]; then
    printf '\nOptional (remove root-level system files if no longer needed):\n'
    if [[ -f "/etc/udev/rules.d/${UDEV_RULE_NAME}" ]]; then
      printf '  sudo rm -f /etc/udev/rules.d/%s && sudo udevadm control --reload\n' "${UDEV_RULE_NAME}"
    fi
    if [[ -f /etc/modules-load.d/uhid.conf ]]; then
      printf '  sudo rm -f /etc/modules-load.d/uhid.conf\n'
    fi
  fi
}

main() {
  local version=""
  local default_prefix="${HOME}/.local"
  local prefix="${default_prefix}"
  local system_install=0
  local from_source=0
  local setup_system=0
  local uninstall=0

  while [[ $# -gt 0 ]]; do
    case "$1" in
      --version)
        [[ $# -ge 2 ]] || die "missing value for --version"
        version="$2"
        shift 2
        ;;
      --version=*)
        version="${1#*=}"
        [[ -n "${version}" ]] || die "missing value for --version"
        shift
        ;;
      --from-source)
        from_source=1
        shift
        ;;
      --prefix)
        [[ $# -ge 2 ]] || die "missing value for --prefix"
        prefix="$2"
        [[ -n "${prefix}" ]] || die "prefix cannot be empty"
        system_install=0
        shift 2
        ;;
      --prefix=*)
        prefix="${1#*=}"
        [[ -n "${prefix}" ]] || die "prefix cannot be empty"
        system_install=0
        shift
        ;;
      --system)
        prefix="/usr/local"
        system_install=1
        shift
        ;;
      --setup-system)
        setup_system=1
        shift
        ;;
      --uninstall)
        uninstall=1
        shift
        ;;
      -h|--help)
        usage
        exit 0
        ;;
      *)
        die "unknown argument: $1 (try --help)"
        ;;
    esac
  done

  prefix="${prefix%/}"
  if [[ -z "${prefix}" ]]; then
    prefix="/"
  fi

  local use_sudo
  use_sudo="$(needs_sudo "${prefix}" "${system_install}")"

  if [[ "${uninstall}" -eq 1 ]]; then
    do_uninstall "${prefix}" "${use_sudo}"
    exit 0
  fi

  local os arch
  os="$(uname -s)"
  if [[ "${os}" != "Linux" ]]; then
    die "unsupported OS '${os}': ${PKG_NAME} supports Linux only"
  fi
  arch="$(uname -m)"

  require_cmd curl tar install mktemp

  local normalized_tag=""
  if [[ -n "${version}" ]]; then
    normalized_tag="$(normalize_tag "${version}")"
  fi

  trap cleanup EXIT
  TMP_DIR="$(mktemp -d)"
  local stage_dir="${TMP_DIR}/stage"
  local installed_label="main"

  if [[ "${from_source}" -eq 1 ]]; then
    build_from_source "${normalized_tag}" "${stage_dir}"
    installed_label="${normalized_tag:-main (source)}"
  elif [[ "${arch}" == "x86_64" ]]; then
    local target_tag=""
    if [[ -n "${normalized_tag}" ]]; then
      target_tag="${normalized_tag}"
      require_cmd sha256sum
      download_and_extract_prebuilt "${target_tag}" "${stage_dir}"
      installed_label="${target_tag}"
    else
      if target_tag="$(resolve_latest_tag)"; then
        require_cmd sha256sum
        download_and_extract_prebuilt "${target_tag}" "${stage_dir}"
        installed_label="${target_tag}"
      else
        info "No prebuilt GitHub Release published yet; falling back to building from source..."
        build_from_source "" "${stage_dir}"
        installed_label="main (source)"
      fi
    fi
  else
    if [[ -n "${normalized_tag}" ]]; then
      info "No prebuilt binary for '${arch}'; building ${normalized_tag} from source..."
      build_from_source "${normalized_tag}" "${stage_dir}"
      installed_label="${normalized_tag} (source)"
    else
      info "No prebuilt binary for '${arch}'; falling back to building from source..."
      build_from_source "" "${stage_dir}"
      installed_label="main (source)"
    fi
  fi

  info "Installing ${PKG_NAME} (${installed_label}) to ${prefix}..."
  local bin
  for bin in "${BINS[@]}"; do
    run_priv "${use_sudo}" install -Dm755 \
      "${stage_dir}/bin/${bin}" \
      "${prefix}/bin/${bin}"
  done

  if [[ -f "${stage_dir}/share/icons/hicolor/scalable/apps/lfd-station.svg" ]]; then
    run_priv "${use_sudo}" install -Dm644 \
      "${stage_dir}/share/icons/hicolor/scalable/apps/lfd-station.svg" \
      "${prefix}/share/icons/hicolor/scalable/apps/lfd-station.svg"
  fi
  if [[ -f "${stage_dir}/share/icons/hicolor/192x192/apps/lfd-station.png" ]]; then
    run_priv "${use_sudo}" install -Dm644 \
      "${stage_dir}/share/icons/hicolor/192x192/apps/lfd-station.png" \
      "${prefix}/share/icons/hicolor/192x192/apps/lfd-station.png"
  fi
  if [[ -f "${stage_dir}/share/licenses/${PKG_NAME}/LICENSE" ]]; then
    run_priv "${use_sudo}" install -Dm644 \
      "${stage_dir}/share/licenses/${PKG_NAME}/LICENSE" \
      "${prefix}/share/licenses/${PKG_NAME}/LICENSE"
  fi
  if [[ -f "${stage_dir}/share/lfd-stationd/${UDEV_RULE_NAME}" ]]; then
    run_priv "${use_sudo}" install -Dm644 \
      "${stage_dir}/share/lfd-stationd/${UDEV_RULE_NAME}" \
      "${prefix}/share/lfd-stationd/${UDEV_RULE_NAME}"
  fi

  refresh_caches "${prefix}" "${use_sudo}"

  local data_home
  data_home="$(xdg_data_home)"

  if [[ "${EUID}" -ne 0 && -x "${prefix}/bin/lfd-stationctl" ]]; then
    info "Configuring user systemd service and SDL hide rules..."
    "${prefix}/bin/lfd-stationctl" install --exec "${prefix}/bin/lfd-stationd" \
      || warn "lfd-stationctl install returned non-zero (see output above)"
  fi

  local persisted_rule=""
  if [[ -f "${prefix}/share/lfd-stationd/${UDEV_RULE_NAME}" ]]; then
    persisted_rule="${prefix}/share/lfd-stationd/${UDEV_RULE_NAME}"
  elif [[ -f "${data_home}/${UDEV_RULE_NAME}" ]]; then
    persisted_rule="${data_home}/${UDEV_RULE_NAME}"
  fi

  local rule_src="${persisted_rule}"
  if [[ -z "${rule_src}" && -f "${stage_dir}/share/lfd-stationd/${UDEV_RULE_NAME}" ]]; then
    rule_src="${stage_dir}/share/lfd-stationd/${UDEV_RULE_NAME}"
  fi

  if [[ "${setup_system}" -eq 1 ]]; then
    setup_system_integration "${rule_src}"
  else
    if [[ "${EUID}" -ne 0 ]] && command -v systemctl >/dev/null 2>&1 && systemctl --user is-active --quiet "${SERVICE_NAME}" 2>/dev/null; then
      info "Restarting active user service ${SERVICE_NAME} to pick up the updated binary..."
      if ! (systemctl --user daemon-reload && systemctl --user restart "${SERVICE_NAME}"); then
        warn "could not restart ${SERVICE_NAME} automatically; run: systemctl --user restart ${SERVICE_NAME}"
      fi
    fi

    local need_udev=0 need_uhid=0
    [[ -f "/etc/udev/rules.d/${UDEV_RULE_NAME}" ]] || need_udev=1
    [[ -e /dev/uhid ]] || need_uhid=1

    if [[ "${need_udev}" -eq 1 || "${need_uhid}" -eq 1 ]]; then
      printf '\nFinish system setup (requires root) so non-root access and virtual DualSense work:\n'
      if [[ "${need_udev}" -eq 1 ]]; then
        printf '  sudo install -Dm644 "%s" /etc/udev/rules.d/%s && sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=input --subsystem-match=hidraw --subsystem-match=misc --subsystem-match=usb\n' \
          "${persisted_rule:-${data_home}/${UDEV_RULE_NAME}}" "${UDEV_RULE_NAME}"
      fi
      if [[ "${need_uhid}" -eq 1 ]]; then
        printf '  sudo modprobe uhid && echo uhid | sudo tee /etc/modules-load.d/uhid.conf >/dev/null\n'
      fi
      printf '  systemctl --user enable --now %s\n' "${SERVICE_NAME}"
    fi
  fi

  printf '\nInstalled %s %s to %s/bin/{lfd-stationd,lfd-stationctl,lfd-station-web}\n' \
    "${PKG_NAME}" "${installed_label}" "${prefix}"

  if [[ ":${PATH:-}:" != *":${prefix}/bin:"* ]]; then
    warn "${prefix}/bin is not in your PATH. Add it to your shell config or run binaries with their full path."
  fi

  printf '\nNote: restart Steam once (if running) so SDL physical-pad hiding takes effect.\n'
  printf '\nLaunch Web Console:\n  %s/bin/lfd-station-web   # then open http://127.0.0.1:19830/\n' "${prefix}"

  local uninstall_cmd
  if [[ "${system_install}" -eq 1 ]]; then
    uninstall_cmd="curl -fsSL https://raw.githubusercontent.com/${REPO}/main/install.sh | bash -s -- --system --uninstall"
  elif [[ "${prefix}" != "${default_prefix}" ]]; then
    uninstall_cmd="./install.sh --prefix \"${prefix}\" --uninstall"
  else
    uninstall_cmd="curl -fsSL https://raw.githubusercontent.com/${REPO}/main/install.sh | bash -s -- --uninstall"
  fi
  printf '\nUninstall:\n  %s\n' "${uninstall_cmd}"
}

main "$@"
