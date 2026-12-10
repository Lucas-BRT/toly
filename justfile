# Recipes to install toly from this checkout and to work on it. `just` lists them.

# Where toly is installed: the same place as install.sh, so `toly update` can replace it.
install_dir := env_var_or_default("TOLY_INSTALL_DIR", env_var("HOME") / ".local" / "bin")
toly := install_dir / "toly"
# Where an earlier `just install`, which used `cargo install`, put it.
cargo_root := env_var_or_default("CARGO_INSTALL_ROOT", env_var_or_default("CARGO_HOME", env_var("HOME") / ".cargo"))

# List the recipes.
default:
    @just --list --unsorted

# Build this checkout, install it where install.sh does and set up shell completion.
[group('install')]
install:
    #!/usr/bin/env bash
    set -euo pipefail
    # A build of `main` or of a release tag is stable; any other branch follows `develop`, so
    # `toly update` compares it with the rolling preview release by commit.
    channel="${TOLY_RELEASE_CHANNEL:-}"
    if [ -z "$channel" ]; then
      if [ "$(git rev-parse --abbrev-ref HEAD)" = main ] || git describe --exact-match --tags HEAD >/dev/null 2>&1; then
        channel=stable
      else
        channel=preview
      fi
    fi
    TOLY_RELEASE_CHANNEL="$channel" cargo build --locked --release -p toly
    install -Dm755 "${CARGO_TARGET_DIR:-target}/release/toly" "{{ toly }}"
    # An earlier `just install` left a copy that Cargo manages and `toly update` refuses to
    # replace; it would also come first in PATH.
    if cargo install --list --root "{{ cargo_root }}" 2>/dev/null | grep -q '^toly '; then
      cargo uninstall --root "{{ cargo_root }}" toly >/dev/null 2>&1 &&
        echo "Removed the earlier copy in {{ cargo_root }}/bin; toly now lives in {{ install_dir }}."
      # mise keeps a shim for what Cargo's bin had; it would now point at nothing.
      if command -v mise >/dev/null 2>&1; then
        mise reshim || echo "Warning: run 'mise reshim' so 'toly' resolves to {{ toly }}." >&2
      fi
    fi
    case ":$PATH:" in
      *":{{ install_dir }}:"*) ;;
      *) echo "Add {{ install_dir }} to PATH to run toly directly." ;;
    esac
    resolved="$(command -v toly || true)"
    if [ -n "$resolved" ] && [ "$resolved" != "{{ toly }}" ]; then
      echo "Warning: 'toly' in PATH resolves to $resolved instead of {{ toly }}." >&2
    fi
    # Until data of tayassu, the former name, is moved, toly only runs `migrate`.
    old="${XDG_CONFIG_HOME:-$HOME/.config}/tayassu"
    if [ -d "$old" ] && [ ! -L "$old" ]; then
      echo "Found data from tayassu. Close its sessions, then run: {{ toly }} migrate"
      exit 0
    fi
    "{{ toly }}" setup completion ||
      echo "Warning: no shell completion; retry with 'toly setup completion'."
    "{{ toly }}" --version

# Pull the current branch (fast-forward only) and install it.
[group('install')]
update:
    git pull --ff-only
    just install

# Show what uninstalling would remove, without removing anything.
[group('install')]
uninstall-preview:
    "{{ toly }}" uninstall --dry-run

# Remove the binary, shell hooks and timer; accounts and logins are kept. Asks first.
[group('install')]
uninstall *flags:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ ! -x "{{ toly }}" ]; then
      echo "toly is not installed at {{ toly }}" >&2
      exit 1
    fi
    # Stops here, with nothing removed, if the confirmation is refused.
    "{{ toly }}" uninstall {{ flags }}
    # A copy an earlier `just install` left with Cargo goes too, unless this was `--dry-run`.
    if [ ! -e "{{ toly }}" ] && cargo install --list --root "{{ cargo_root }}" 2>/dev/null | grep -q '^toly '; then
      cargo uninstall --root "{{ cargo_root }}" toly
    fi

# Uninstall and DELETE configuration, state, profiles and their logins. Asks first.
[group('install')]
purge:
    just uninstall --purge

# Wrap the provider commands so that they go through toly (optional).
[group('setup')]
shell-wrappers:
    "{{ toly }}" setup shell

# Install the systemd timer that probes quotas in the background (optional).
[group('setup')]
probe-timer:
    "{{ toly }}" setup

# Run this checkout without installing it, for example `just run ls`.
[group('develop')]
run *args:
    cargo run --locked --release -p toly -- {{ args }}

# Preview the armadillos; needs a terminal of at least 80x24.
[group('develop')]
mascot *args:
    cargo run --locked --release -p toly-mascot-preview -- {{ args }}

# Run the tests (needs cargo-nextest).
[group('develop')]
test *args:
    cargo nextest run --locked --workspace {{ args }}

# Check formatting and lints, as the pre-push hook does.
[group('develop')]
lint:
    cargo fmt --check
    topcoat fmt --check apps/toly-server/src
    cargo clippy --locked --workspace --all-targets -- -D warnings

# Format the code.
[group('develop')]
fmt:
    cargo fmt
    topcoat fmt apps/toly-server/src

# Run the Topcoat server in dev mode.
[group('develop')]
server-dev:
    cd apps/toly-server && topcoat dev

# Run headless browser E2E checks against the server (skips if Playwright is unavailable).
[group('develop')]
server-e2e url="http://127.0.0.1:38746":
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v node >/dev/null 2>&1 || ! node -e "import('playwright')" >/dev/null 2>&1; then
      echo "Skipping browser E2E: node/playwright not available."
      exit 0
    fi
    TOLY_SERVER_URL="{{ url }}" node apps/toly-server/tests/e2e-browser.mjs

# Everything CI checks.
[group('develop')]
check: lint test

# Use the versioned Git hooks in this clone.
[group('develop')]
hooks:
    git config core.hooksPath .githooks
