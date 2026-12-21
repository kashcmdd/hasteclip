#!/bin/sh
# Render the NitroClip icons from the Nitro constellation mark (pure Python).
set -e
cd "$(dirname "$0")/.."
exec python3 scripts/nitro_icons.py
