#!/usr/bin/env bash
# Packs the folder of a Linux release archive into an AppImage: one executable file with both programs in it.
# Usage: appimage.sh FOLDER OUTPUT.AppImage
# The folder holds openosaka, openosaka-wallpaper, openosaka.desktop, openosaka.png and LICENSE. The game's own libraries
# (ALSA, libstdc++) stay the system's, as for the archive.
set -euo pipefail

folder=${1:?usage: appimage.sh FOLDER OUTPUT.AppImage}
output=${2:?usage: appimage.sh FOLDER OUTPUT.AppImage}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# fetch URL SHA256 FILE: a release can be replaced under its tag, so the contents are pinned too.
fetch() {
  curl --proto '=https' --tlsv1.2 --retry 5 -sSfL -o "$3" "$1"
  echo "$2  $3" | sha256sum --check --quiet
}
fetch https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
  ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 "$work/appimagetool"
# The start of the file, which mounts the rest and runs it. It is static: it needs `fusermount`, not libfuse2.
fetch https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
  2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d "$work/runtime"
chmod +x "$work/appimagetool"

app="$work/OpenOsaka.AppDir"
# The programs look for each other in their own folder.
install -Dm755 -t "$app/usr/bin" "$folder/openosaka" "$folder/openosaka-wallpaper"
install -Dm644 -t "$app" "$folder/openosaka.desktop" "$folder/openosaka.png" "$folder/LICENSE"
ln -s usr/bin/openosaka "$app/AppRun"

# The tool is an AppImage itself; a build container has no FUSE to mount it with.
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$work/appimagetool" --no-appstream --runtime-file "$work/runtime" "$app" "$output"
chmod +x "$output"
