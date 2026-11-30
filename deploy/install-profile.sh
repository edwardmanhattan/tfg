#!/usr/bin/env bash
# Run as the Nix owner (edward on the laptop), from the repository root.
# No root needed: single-user Nix writes /nix/var/nix/profiles/tfg directly.
set -euo pipefail

NIX=${NIX:-"$HOME/.nix-profile/bin/nix"}
PROFILE=/nix/var/nix/profiles/tfg

"$NIX" build .#tfg .#cage .#mesa .#vulkan-loader .#wayland .#grim
"$NIX" profile add --profile "$PROFILE" .#tfg .#cage .#mesa .#vulkan-loader .#wayland .#grim

ls -l "$PROFILE/bin/tfg" "$PROFILE/bin/cage"
"$PROFILE/bin/tfg" --version
