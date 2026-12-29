#!/usr/bin/env bash
# Собирает установщик и latest.json: pack.sh <quadro.exe> <WebView2Loader.dll> <куда>
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
exe=$(realpath "$1"); dll=$(realpath "$2"); mkdir -p "$3"; out=$(realpath "$3")
ver=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
xray=v26.7.11
xsum=af801b62c4d41d248d3db8016d4c6e2a7ccfb7ed443e3738aeb6f9e062321512
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
zip=${XRAY_ZIP:-$tmp/xray.zip}
[ -f "$zip" ] || curl -fsSL --retry 3 -o "$zip" "https://github.com/XTLS/Xray-core/releases/download/$xray/Xray-windows-64.zip"
echo "$xsum  $zip" | sha256sum -c -
mkdir -p "$tmp/x" "$tmp/bin/bin" "$tmp/bin/licenses"
unzip -q "$zip" -d "$tmp/x"
cp "$exe" "$tmp/bin/quadro-browser.exe"; cp "$dll" "$tmp/bin/WebView2Loader.dll"
cp "$tmp/x/xray.exe" "$tmp/bin/bin/"; cp "$tmp/x/LICENSE" "$tmp/bin/licenses/LICENSE-Xray.txt"
python3 "$root/installer/trim_geo.py" "$tmp/x/geoip.dat" "$tmp/bin/bin/geoip.dat" ru private
python3 "$root/installer/trim_geo.py" "$tmp/x/geosite.dat" "$tmp/bin/bin/geosite.dat" category-ru
(cd "$root/installer" && makensis -V2 -DVER="$ver" -DBIN="$tmp/bin" -DOUT="$out/Quadro-Browser-Setup.exe" quadro.nsi)
python3 - "$root/CHANGELOG.md" "$ver" "$out" <<'P'
import hashlib,json,re,sys
log,ver,out=sys.argv[1:]
m=re.search(r'^## '+re.escape(ver)+r'\s*\n(.*?)(?=^## |\Z)',open(log,encoding='utf-8').read(),re.M|re.S)
if not m: sys.exit(f'В CHANGELOG.md нет раздела «## {ver}»')
notes=m[1].strip();b=open(out+'/Quadro-Browser-Setup.exe','rb').read()
json.dump({'version':ver,'sha256':hashlib.sha256(b).hexdigest(),'size':len(b),'notes':notes.replace('- ','• ')},open(out+'/latest.json','w',encoding='utf-8'),ensure_ascii=False,indent=1)
open(out+'/notes.md','w',encoding='utf-8').write(notes+'\n')
P
