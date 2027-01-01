#!/usr/bin/env bash
set -euo pipefail
target="${CARGO_TARGET_DIR:?}"
tools="$target/tools"
mkdir -p "$tools"
fetch() {
  if [[ ! -f "$tools/$1" ]]; then
    curl -fsSL --retry 3 "$2" -o "$tools/$1"
  fi
  echo "$3  $tools/$1" | shasum -a 256 -c -
}
fetch kotlin.zip https://github.com/JetBrains/kotlin/releases/download/v2.2.21/kotlin-compiler-2.2.21.zip a623871f1cd9c938946948b70ef9170879f0758043885bbd30c32f024e511714
fetch jna.jar https://repo.maven.apache.org/maven2/net/java/dev/jna/jna/5.17.0/jna-5.17.0.jar b3a9408e7c51e08ef0e3bfcc08f443f6ec0f6191ba8cd7c18d53d2b22e5bdbc0
unzip -qo "$tools/kotlin.zip" -d "$tools"
export JAVA_OPTS="-XX:ActiveProcessorCount=6 -Xmx2g"
unzip -qo "$target/dist/kotlin.zip" -d "$target/generated"
compiler="$tools/kotlinc/bin/kotlinc"
jna="$tools/jna.jar"
jarfile="$target/dist/superbean.jar"
"$compiler" "$target"/generated/uniffi/superbean_uniffi/*.kt -cp "$jna" -d "$jarfile"
for pair in darwin-aarch64/libsuperbean_uniffi.dylib linux-x86-64/libsuperbean_uniffi.so win32-x86-64/superbean_uniffi.dll; do
  mkdir -p "$target/jna/${pair%/*}"
  cp "$target/dist/${pair#*/}" "$target/jna/$pair"
done
jar uf "$jarfile" -C "$target/jna" .
"$compiler" crates/uniffi/tests/Check.kt -cp "$jna:$jarfile" -include-runtime -d "$target/test.jar"
java -Djna.nosys=true -cp "$target/test.jar:$jna:$jarfile" CheckKt
