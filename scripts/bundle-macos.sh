#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
APP_PATH="${1:-/Applications/OhMyMpeg.app}"
BUNDLE_ID="dev.ohmympeg.app"

export PATH="/opt/homebrew/opt/rustup/bin:$PATH"

cd "$ROOT_DIR"
cargo build -p ohmympeg --release

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

ICONSET="$TMP_DIR/AppIcon.iconset"
mkdir -p "$ICONSET"

python3 - "$ICONSET" <<'PY'
import math, os, struct, sys, zlib

iconset = sys.argv[1]

def write_png(path, w, h, rgba):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    raw = bytearray()
    stride = w * 4
    for y in range(h):
        raw.append(0)
        raw.extend(rgba[y * stride : (y + 1) * stride])
    sig = b"\x89PNG\r\n\x1a\n"
    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    with open(path, "wb") as f:
        f.write(sig + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw), 6)) + chunk(b"IEND", b""))

def clamp01(v):
    return 0.0 if v < 0.0 else (1.0 if v > 1.0 else v)

def render_icon(size):
    buf = bytearray(size * size * 4)
    s = float(size)
    # Dark obsidian squircle with emerald studio frame and split-comparison glyph.
    for y in range(size):
        ny = ((y + 0.5) / s) * 2.0 - 1.0
        for x in range(size):
            nx = ((x + 0.5) / s) * 2.0 - 1.0
            rad = (abs(nx) ** 4.6 + abs(ny) ** 4.6) ** (1.0 / 4.6)
            edge_px = (0.86 - rad) * (s * 0.5)
            bg_a = clamp01(edge_px + 0.5)
            if bg_a <= 0.0:
                continue

            grad = clamp01((ny + 1.0) * 0.5)
            r = 26.0 - 10.0 * grad
            g = 30.0 - 11.0 * grad
            b = 38.0 - 14.0 * grad

            # Soft emerald studio glow on the right half
            glow_d = math.hypot(nx - 0.16, ny - 0.02)
            glow = clamp01(1.0 - glow_d / 0.85) ** 2.0 * 0.42
            r += (52.0 - r) * glow
            g += (211.0 - g) * glow
            b += (139.0 - b) * glow

            # Subtle glass rim
            rim = clamp01(1.0 - abs(edge_px - 1.4) / 1.4) * (0.20 if ny < 0.0 else 0.08)
            r += (255.0 - r) * rim
            g += (255.0 - g) * rim
            b += (255.0 - b) * rim

            # Rounded inner image card [-0.48..0.48, -0.36..0.36]
            cx = max(abs(nx) - 0.36, 0.0)
            cy = max(abs(ny) - 0.24, 0.0)
            card_sdf = math.hypot(cx, cy) - 0.12
            card_in = clamp01(-card_sdf * s * 0.5 + 0.5)
            card_border = clamp01((max(1.2, s * 0.028) - abs(card_sdf) * s * 0.5) + 0.5)

            if card_in > 0.0:
                # Left half subtle dark, right half vibrant emerald fill
                if nx < 0.0:
                    cr, cg, cb = 34.0, 40.0, 50.0
                else:
                    cr, cg, cb = 46.0, 204.0, 128.0
                # Sun dot in top-left + mountain silhouette
                sun = clamp01((0.09 - math.hypot(nx + 0.23, ny + 0.12)) * s * 0.5 + 0.5)
                if sun > 0.0:
                    cr, cg, cb = 242.0, 246.0, 250.0
                # Crisp vertical split bar at nx == 0
                split_w = max(1.2, s * 0.028)
                split_a = clamp01((split_w - abs(nx) * s * 0.5) + 0.5)
                cr = cr + (250.0 - cr) * split_a
                cg = cg + (252.0 - cg) * split_a
                cb = cb + (255.0 - cb) * split_a
                r = r + (cr - r) * card_in * 0.92
                g = g + (cg - g) * card_in * 0.92
                b = b + (cb - b) * card_in * 0.92

            if card_border > 0.0:
                r = r + (238.0 - r) * card_border * 0.85
                g = g + (244.0 - g) * card_border * 0.85
                b = b + (248.0 - b) * card_border * 0.85

            idx = (y * size + x) * 4
            buf[idx] = int(round(clamp01(r / 255.0) * 255.0))
            buf[idx + 1] = int(round(clamp01(g / 255.0) * 255.0))
            buf[idx + 2] = int(round(clamp01(b / 255.0) * 255.0))
            buf[idx + 3] = int(round(bg_a * 255.0))
    return buf

for base, scale in [(16, 1), (16, 2), (32, 1), (32, 2), (128, 1), (128, 2), (256, 1), (256, 2), (512, 1), (512, 2)]:
    px = base * scale
    suffix = f"@{scale}x" if scale > 1 else ""
    write_png(os.path.join(iconset, f"icon_{base}x{base}{suffix}.png"), px, px, render_icon(px))
PY

iconutil -c icns "$ICONSET" -o "$TMP_DIR/AppIcon.icns"

pkill -x ohmympeg 2>/dev/null || true

rm -rf "$APP_PATH"
mkdir -p "$APP_PATH/Contents/MacOS" "$APP_PATH/Contents/Resources"

cp "$ROOT_DIR/target/release/ohmympeg" "$APP_PATH/Contents/MacOS/ohmympeg"
chmod +x "$APP_PATH/Contents/MacOS/ohmympeg"
cp "$TMP_DIR/AppIcon.icns" "$APP_PATH/Contents/Resources/AppIcon.icns"

cat > "$APP_PATH/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>OhMyMpeg</string>
  <key>CFBundleExecutable</key>
  <string>ohmympeg</string>
  <key>CFBundleIconFile</key>
  <string>AppIcon</string>
  <key>CFBundleIdentifier</key>
  <string>${BUNDLE_ID}</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>OhMyMpeg</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>0.1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSMinimumSystemVersion</key>
  <string>14.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key>
      <string>Image</string>
      <key>CFBundleTypeRole</key>
      <string>Viewer</string>
      <key>LSHandlerRank</key>
      <string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>public.image</string>
        <string>public.png</string>
        <string>public.jpeg</string>
        <string>org.webmproject.webp</string>
        <string>public.heic</string>
        <string>public.avif</string>
        <string>com.compuserve.gif</string>
        <string>public.tiff</string>
        <string>com.microsoft.bmp</string>
        <string>com.microsoft.ico</string>
      </array>
    </dict>
    <dict>
      <key>CFBundleTypeName</key>
      <string>Video</string>
      <key>CFBundleTypeRole</key>
      <string>Viewer</string>
      <key>LSHandlerRank</key>
      <string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>public.movie</string>
        <string>public.mpeg-4</string>
        <string>com.apple.quicktime-movie</string>
        <string>org.matroska.mkv</string>
        <string>org.webmproject.webm</string>
        <string>public.avi</string>
        <string>com.apple.m4v-video</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
PLIST

codesign --force --deep --sign - --identifier "$BUNDLE_ID" "$APP_PATH"
codesign --verify --verbose=2 "$APP_PATH"
echo "Bundled and signed: $APP_PATH"
