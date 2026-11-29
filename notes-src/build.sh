#!/bin/sh
# a Notes felület összeállítása: ui/m/notes/notes.js (GlassHub) és server/static/notes.html (telefon)
set -e
cd "$(dirname "$0")"
G="$(cd .. && pwd)"
[ -d node_modules ] || npm ci --silent
npx esbuild src/app.js --bundle --minify --format=iife --target=chrome100,safari15 --outfile=$G/ui/m/notes/notes.js --log-level=warning
G="$G" python3 - <<'PY'
import re
import os; G=os.environ['G']
h=open(G+'/ui/m/notes/index.html').read()
css=open(G+'/ui/styles.css').read()+'\n'+open(G+'/ui/m/notes/notes.css').read()
h=re.sub(r'<!--css-->.*?<!--/css-->', lambda m:'<style>'+css+'</style>', h, flags=re.S)
h=re.sub(r'<!--embed-->.*?<!--/embed-->', '<link rel="manifest" href="/notes/manifest.webmanifest"><link rel="icon" href="/notes/icon.svg"><link rel="apple-touch-icon" href="/notes/icon.svg"><meta name="apple-mobile-web-app-capable" content="yes">', h, flags=re.S)
fx=open(G+'/ui/fx.js').read()
js=open(G+'/ui/m/notes/notes.js').read()
h=h.replace('<script src="../../fx.js"></script>', '<script>'+fx.replace('</script','<\\/script')+'</script>')
h=h.replace('<script src="notes.js"></script>', '<script>'+js.replace('</script','<\\/script')+'</script>')
open(G+'/server/static/notes.html','w').write(h)
print('notes.html', len(h)//1024, 'kB')
PY
