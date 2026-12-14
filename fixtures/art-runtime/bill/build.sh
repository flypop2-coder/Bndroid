# Sourced by build-app.sh after defining sign_app and align_and_sign.
BILL="$ROOT/fixtures/art-runtime/bill"
mkdir -p "$OUT/packages"
"$TOOLS/aapt2" compile --dir "$BILL/base/res" -o "$OUT/ids.zip"
for module in base amount bill zh; do
  work="$OUT/$module"
  mkdir -p "$work/classes" "$work/dex"
  resources=(-I "$ANDROID")
  if [[ $module == base ]]; then
    mkdir -p "$work/generated"
    resources+=("$OUT/ids.zip" --java "$work/generated")
  elif [[ $module == zh ]]; then
    resources+=(-A "$BILL/zh/assets")
  fi
  "$TOOLS/aapt2" link -o "$work/unsigned.apk" --version-code 2 \
    --manifest "$BILL/$module/AndroidManifest.xml" "${resources[@]}"
  if [[ $module == zh ]]; then
    if [[ "$1" == --bill-expanded ]]; then
      # Exercise a large signed resource split in a temporary directory.
      # Stream the asset in chunks, leaving the standard bill fixture small.
      python3 - "$work/unsigned.apk" <<'PY'
import sys
import zipfile
with zipfile.ZipFile(sys.argv[1], "a") as archive:
    with archive.open(zipfile.ZipInfo("assets/expanded.bin"), "w") as output:
        block = bytes(1024**2)
        for _ in range(56):
            output.write(block)
PY
    fi
    align_and_sign "$work/unsigned.apk" "$OUT/packages/$module.apk"
    continue
  fi
  src=("$BILL/$module/"*.java)
  if [[ $module == base ]]; then
    src+=("$work/generated/org/bndroid/bill/R.java")
  fi
  javac --release 8 -encoding UTF-8 -classpath "$ANDROID:$OUT/base/classes:$OUT/amount/classes" \
    -d "$work/classes" "${src[@]}"
  cp_args=(--lib "$ANDROID")
  if [[ $module == bill ]]; then
    cp_args+=(--classpath "$OUT/base/classes" --classpath "$OUT/amount/classes")
  fi
  "$TOOLS/d8" --min-api 28 "${cp_args[@]}" --output "$work/dex" \
    "$work/classes/org/bndroid/bill/"*.class
  sign_app "$work" "$OUT/packages/$module.apk"
done
echo "BILL_DIR=$OUT/packages"
