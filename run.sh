#!/bin/sh
# Build and run from a WSL terminal.
#   ./run.sh [game|engine|test]   the Windows build (real GPU), same as run.cmd
#   ./run.sh wsl                  the Apartment's editor inside WSL (slow: renders on the CPU)
cd "$(dirname "$0")" || exit 1

if [ "$1" = wsl ]; then
    shift
    if ! command -v pkg-config >/dev/null || ! pkg-config --exists alsa libudev; then
        echo "error: WSL libraries missing. Run: sudo apt install -y pkg-config libasound2-dev libudev-dev" >&2
        exit 1
    fi
    [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
    # On the Linux disk: faster, and apart from the Windows build in target/.
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cargo-target/custom-engine}"
    # The game's own editor (the engine's with its Rust code) opening its project,
    # its C++ built first, and its own game beside it for In Its Own Program.
    game=test_level
    cargo build --bin apartment_editor --bin apartment --bin nos_header_tool --bin nos_build_tool || exit
    cargo run -q --bin nos_build_tool -- "$game" || exit
    exec cargo run --bin apartment_editor -- --project "$game" "$@"
fi

case "$(pwd -P)" in
    /mnt/?/*) exec cmd.exe /c run.cmd "$@" ;;
    *) echo "error: the repo must be on a Windows drive (/mnt/c, /mnt/d...) for this." >&2; exit 1 ;;
esac
