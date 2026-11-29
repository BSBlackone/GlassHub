# GlassHub

Minden Glass app egy programban, egy ablakban, ugyanazzal az üveges dizájnnal:

| Rész | Mit tud | Windows | macOS |
|---|---|---|---|
| **GlassShare** | Képernyőmegosztás hanggal és távvezérléssel, interneten át | ✔ | nézőként ✔, megosztás később |
| **GlassCam** (+ Pro) | A telefon kamerája webkameraként, háttér elmosás és szűrők | ✔ | – (virtuális kamerához Apple fejlesztői aláírás kell) |
| **GlassKey** | Egy billentyűzet és egér több géphez, Mac és Windows között is | ✔ | ✔ |
| **Notes** | Közös jegyzetek élőben, formázással; meghívás kóddal vagy QR-kóddal, telefonon is (`/notes`), jog elvehető | ✔ | ✔ |
| **GlassDownload** | Letöltéskezelő szüneteltetéssel, sebességkorláttal, ütemezéssel | ✔ | ✔ |
| **Kezdőlap** | Áttekintés, közös címjegyzék (ébresztés, kapcsolódás), beállítások, frissítés | ✔ | ✔ |

Bezáráskor a tálcára (menüsorba) kerül, így a GlassKey és a letöltések tovább futnak. Gyorsváltás: Ctrl+1 … Ctrl+6.

## Letöltés és frissítés

A kész program a [Releases](https://github.com/BSBlackone/glasshub/releases) oldalon van (`GlassHub.exe`, illetve `GlassHub-mac.dmg`).
A GlassHub magától frissít: a legutóbbi kiadásban `GlassHub` kezdetű `.exe` (macOS-en `.dmg`) fájlt keres.

## Felépítés

```
src-tauri/        Tauri 2 program (Rust): main.rs + share/, cam/, key/, download/, hub.rs
crates/gs-native  GlassShare natív motor (DXGI rögzítés, Media Foundation kódolás, webrtc-rs)
crates/gc-engine  GlassCam WebRTC motor
crates/gc-vcam    GlassCam virtuális kamera (DirectShow DLL, 64 és 32 bit, külön fordítva)
crates/gk-core    GlassKey közös protokoll
notes-src/        Notes felület forrása (Yjs + Tiptap); ./build.sh → ui/m/notes/notes.js és server/static/notes.html
ui/               index.html + shell.js: fülek; ui/m/<rész>/ az egyes részek felülete (iframe-ben)
server/           jelzőszerver + a GlassCam telefonos oldala (Render: glassshare-signal.onrender.com)
vendor/           javított webrtc-dtls és webrtc-sctp
```

A részek parancsai előtaggal futnak (`s_`, `c_`, `k_`, `d_`, `h_`); az `ui/embed.js` teszi hozzá az előtagot.

## Fordítás

Windowsra Linuxról (MinGW): `./build-windows.sh` → `GlassHub.exe`.
Windowsra és macOS-re GitHub Actions-szel: `.github/workflows/build.yml` (a futás „Artifacts” részéből tölthető le).

## Notes: hol vannak a jegyzetek?

Minden jegyzet teljes egészében megvan minden résztvevő eszközén (gépen: `%LOCALAPPDATA%\Glass\notes`, telefonon: a böngészőben).
A szerver csak továbbítja a változásokat, és amíg fut, ideiglenesen őrzi őket; újraindulás után az első belépő eszköz visszatölti.
A taglistát a tulajdonos aláírja (Ed25519), így a szerver újraindulás után is tudja, ki léphet be, és a visszavont tagot azonnal kizárja.
