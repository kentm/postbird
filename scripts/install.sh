#!/usr/bin/env bash
set -euo pipefail

project_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
bin_dir="${HOME}/.local/bin"

cd "$project_dir"
if ! command -v rsvg-convert >/dev/null; then
  echo "Installing Postbird's icons requires rsvg-convert (the librsvg package)." >&2
  exit 1
fi
cargo build --release --locked

# GTK's symbolic SVG loader does not preserve Lucide's stroked outlines.
# Rasterize with librsvg, then let GTK recolor the monochrome alpha masks.
# Multiple sizes keep the icons sharp at different display scales.
icon_build_dir="$project_dir/target/postbird-icons"
icon_sizes=(16 22 24 32 48 64 96 128)
for size in "${icon_sizes[@]}"; do
  mkdir -p "$icon_build_dir/${size}x${size}"
  for icon in src/icons/*.svg; do
    name="$(basename "$icon" .svg)"
    rsvg-convert --width "$size" --height "$size" "$icon" \
      --output "$icon_build_dir/${size}x${size}/postbird-${name}-symbolic.symbolic.png"
  done
done

install -Dm755 target/release/postbird "$bin_dir/postbird"
install -Dm644 data/io.github.postbird.Mail.desktop "$data_dir/applications/io.github.postbird.Mail.desktop"
app_icon=io.github.postbird.Mail
scalable_icon="$data_dir/icons/hicolor/scalable/apps/$app_icon.svg"
omarchy_root=${OMARCHY_PATH:-/usr/share/omarchy}
if [[ -d "$omarchy_root/icons/papercraft" ]] && command -v omarchy-theme-set-icons >/dev/null; then
  # Omarchy owns the scalable link. Its dock falls back to this PNG in Original
  # or in a custom set that doesn't supply an icon for the app.
  install -Dm644 "data/$app_icon.png" "$data_dir/icons/hicolor/256x256/apps/$app_icon.png"
  templates="$data_dir/postbird/omarchy"
  mkdir -p "$templates"
  rendered_template=$(mktemp "$templates/.papercraft.XXXXXX")
  trap 'rm -f -- "$rendered_template"' EXIT
  sed -E 's/(fill|stop-color)="#[[:xdigit:]]{6}" data-omarchy="([^"]+)"/\1="{{ \2 }}"/g' \
    "data/$app_icon.svg" > "$rendered_template"
  mv -f -- "$rendered_template" "$templates/papercraft.svg.tpl"
  trap - EXIT
  install -m644 "data/$app_icon.arcade.svg.tpl" "$templates/arcade.svg.tpl"
  for set_name in papercraft arcade; do
    set_dir="$HOME/.config/omarchy/icons/$set_name"
    mkdir -p "$set_dir"
    if [[ ! -e "$set_dir/$app_icon.svg" && ! -L "$set_dir/$app_icon.svg" &&
          ! -e "$set_dir/$app_icon.svg.tpl" && ! -L "$set_dir/$app_icon.svg.tpl" ]]; then
      ln -s "$templates/$set_name.svg.tpl" "$set_dir/$app_icon.svg.tpl"
    fi
  done
  # Migrate only this app's previously installed artwork. Keep custom icons.
  if [[ -f "$scalable_icon" && ! -L "$scalable_icon" ]]; then
    previous_hash=d115415548b60649f80bc98cb0be89c8365b315ac796a5274b283a56f8098837
    if cmp -s "data/$app_icon.svg" "$scalable_icon" || [[ $(sha256sum -- "$scalable_icon") == "$previous_hash "* ]]; then
      rm -- "$scalable_icon"
    fi
  fi
  OMARCHY_PATH="$omarchy_root" omarchy-theme-set-icons
else
  install -Dm644 "data/$app_icon.svg" "$scalable_icon"
fi
install -Dm644 data/io.github.postbird.Mail.metainfo.xml "$data_dir/metainfo/io.github.postbird.Mail.metainfo.xml"
for icon in src/icons/*.svg; do
  name="$(basename "$icon" .svg)"
  for size in "${icon_sizes[@]}"; do
    install -Dm644 "$icon_build_dir/${size}x${size}/postbird-${name}-symbolic.symbolic.png" \
      "$data_dir/icons/hicolor/${size}x${size}/actions/postbird-${name}-symbolic.symbolic.png"
  done
  # Remove the old SVG so GTK cannot prefer it over the corrected PNGs.
  rm -f "$data_dir/icons/hicolor/scalable/actions/postbird-${name}-symbolic.svg"
done
install -Dm644 src/icons/LICENSE "$data_dir/doc/postbird/LICENSE.lucide"

command -v update-desktop-database >/dev/null && update-desktop-database "$data_dir/applications" || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -f -t "$data_dir/icons/hicolor" || true

echo "Postbird installed. Launch it from your application menu or run: $bin_dir/postbird"
