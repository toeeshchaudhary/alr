#!/usr/bin/env bash
# Phase 5 packaging: build the release `alr` binary, create a signed runtime manifest
# (sha256 per file + RSA signature) and a distributable tar.zst bundle.
# Output: dist/alr-<version>-<arch>.tar.zst (+ .sha256, manifest.json, manifest.json.sig, cert.pem)
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VER="$(grep -m1 '^version' "$ROOT/alr/Cargo.toml" | sed 's/.*"\(.*\)".*/\1/')"
ARCH="$(uname -m)"
NAME="alr-${VER}-${ARCH}"
DIST="$ROOT/dist"
STAGE="$DIST/.stage/$NAME"
rm -rf "$STAGE" && mkdir -p "$STAGE/scripts"
echo "building release binary..."
(cd "$ROOT/alr" && cargo build --release -p alr 2>&1 | tail -1)
cp "$ROOT/alr/target/release/alr" "$STAGE/alr"
cp "$ROOT/LICENSE" "$STAGE/LICENSE"
cp "$ROOT/README.md" "$STAGE/README.md"
cp "$ROOT"/scripts/fetch-android16-sysroot.sh "$ROOT"/scripts/assemble_sysroot.py \
   "$ROOT"/scripts/fetch-qemu-aarch64.sh "$ROOT"/scripts/fetch-arm64-cross.sh "$ROOT"/scripts/fetch-mangohud.sh "$ROOT"/scripts/fetch-play-store.sh "$STAGE/scripts/"
chmod +x "$STAGE/alr" "$STAGE/scripts/"*.sh
# signed, versioned runtime manifest
python3 - "$STAGE" "$VER" "$ARCH" <<'PY'
import hashlib, json, os, sys, time
stage, ver, arch = sys.argv[1], sys.argv[2], sys.argv[3]
files = []
for dp, _, fns in os.walk(stage):
    for fn in sorted(fns):
        p = os.path.join(dp, fn)
        rel = os.path.relpath(p, stage)
        if rel.startswith("manifest.json"): continue
        data = open(p, "rb").read()
        files.append({"path": rel, "size": len(data), "sha256": hashlib.sha256(data).hexdigest()})
manifest = {
    "name": "alr", "version": ver, "architecture": arch,
    "aosp_baseline": "android-16.0.0_r1", "built_unix": int(time.time()),
    "files": sorted(files, key=lambda f: f["path"]),
}
open(os.path.join(stage, "manifest.json"), "w").write(json.dumps(manifest, indent=2) + "\n")
PY
# signing key/cert (cached; override with ALR_SIGN_KEY / ALR_SIGN_CERT)
SIGN_DIR="$HOME/.cache/alr/signing"
mkdir -p "$SIGN_DIR"
KEY="${ALR_SIGN_KEY:-$SIGN_DIR/release-key.pem}"
CERT="${ALR_SIGN_CERT:-$SIGN_DIR/release-cert.pem}"
if [ ! -f "$KEY" ] || [ ! -f "$CERT" ]; then
  openssl req -x509 -newkey rsa:2048 -keyout "$KEY" -out "$CERT" -days 3650 -nodes \
    -subj "/CN=ALR Release Signing/O=droidcompat" >/dev/null 2>&1
fi
openssl dgst -sha256 -sign "$KEY" -out "$STAGE/manifest.json.sig" "$STAGE/manifest.json"
cp "$CERT" "$STAGE/cert.pem"
(cd "$DIST/.stage" && bsdtar -caf "$DIST/$NAME.tar.zst" "$NAME")
(cd "$DIST" && sha256sum "$NAME.tar.zst" > "$NAME.tar.zst.sha256")
rm -rf "$DIST/.stage"
echo "bundle:  $DIST/$NAME.tar.zst"
echo "sha256:  $(cat "$DIST/$NAME.tar.zst.sha256")"
echo "manifest signature: RSA-SHA256 (cert: $CERT)"
echo "verify:  tar --zstd -xf $DIST/$NAME.tar.zst -C /tmp && cd /tmp/$NAME && openssl dgst -sha256 -verify <(openssl x509 -in cert.pem -pubkey -noout) -signature manifest.json.sig manifest.json"
