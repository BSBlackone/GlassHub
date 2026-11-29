# GlassHub

Az összes Glass alkalmazás indítója, telepítője és frissítője, a GlassShare-rel azonos üveges felülettel (Tauri + Rust).

## Használat
Indítsd el a **GlassHub.exe**-t (egyetlen fájl, telepítés nélkül fut; a WebView2 a Windows 10/11 része).

**Alkalmazások**
- Kártyánként: állapot (Fut / Telepítve / Frissíthető / Nincs telepítve), telepített és legújabb verzió.
- Indítás, Bezárás, Telepítés, Frissítés egy gombbal; futó appnál a frissítés bezárja, frissíti és újraindítja.
- „Összes frissítése”, ha több app is frissíthető.
- Fogaskerék: a program helye (Tallózás), GitHub tároló, letöltendő fájl neve, asztali parancsikon, eltávolítás.
- „Saját app hozzáadása”: bármilyen .exe felvehető, GitHub frissítéssel vagy anélkül.

**Hol keresi az appokat:** a beállított helyen, a fejlesztői mappákban
(`A:\screenshare-app\GlassShare.exe`, `A:\GlassCam\GlassCam.exe`, `A:\GlassKey\GlassKey.exe`,
`A:\GlassDownload\GlassDownload.exe`), végül a saját telepítési mappájában:
`%LOCALAPPDATA%\GlassHub\apps\<Név>\<Név>.exe`. Ha nincs meg, ide telepít.

**Frissítések:** a GitHub Releases „latest” kiadását nézi. A kiadásban legyen egy `<Név>*.exe` fájl
(pl. `GlassShare.exe`), a tag nagyobb legyen, mint a telepített verzió (pl. `v3.2.0`).
A telepített verziót az .exe fájlverziójából olvassa (a Tauri a `tauri.conf.json` verzióját írja bele).
Alapértelmezett tárolók: `BSBlackone/GlassShare`, `BSBlackone/GlassCam`, `BSBlackone/GlassKey`,
`BSBlackone/GlassDownload`, a GlassHub saját magához: `BSBlackone/GlassHub` (mind átírható).

**Eszközök (közös címjegyzék):** név, GlassShare azonosító, IP/gépnév, MAC-cím, típus, megjegyzés.
„Kapcsolódás”: a GlassShare azonosítót a vágólapra teszi és elindítja a GlassShare-t (`--connect <id>` paraméterrel).
„Ébresztés”: Wake-on-LAN csomag a MAC-címre.

**Közös adatok a többi Glass appnak** (`%LOCALAPPDATA%\Glass\`):
- `devices.json` – a címjegyzék: `{ "version": 1, "devices": [ { "id", "name", "gsId", "host", "mac", "kind", "note", "added" } ] }`
- `apps.json` – a telepített appok listája: `{ "apps": [ { "id", "name", "path", "version", "repo" } ] }`

Napló: `%LOCALAPPDATA%\GlassHub\glasshub.log`

## Fordítás
Linuxon (így készült):
```
rustup target add x86_64-pc-windows-gnu   # + mingw-w64 csomag
cd src-tauri
cargo build --release --target x86_64-pc-windows-gnu
# kész: target/x86_64-pc-windows-gnu/release/glasshub.exe → GlassHub.exe
```
Windowson: `cd src-tauri && cargo build --release` (MSVC esetén a WebView2Loader.dll-t az .exe mellé kell tenni,
a beágyazás csak a GNU célnál működik).

Új kiadásnál emeld a verziót a `src-tauri/tauri.conf.json` és `src-tauri/Cargo.toml` fájlban,
majd a GitHub kiadáshoz csatold a `GlassHub.exe`-t.
