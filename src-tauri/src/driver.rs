// GlassDriver: telepített driverek áttekintése, hiányzó/hibás eszközök, driver frissítések keresése és
// telepítése a Windows Update-ből (ugyanazok a hivatalos, aláírt driverek, mint a Windows "Választható
// frissítések" oldalán), driver mentés és visszaállítás (pnputil), videokártya driver gyártói linkek.
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::Emitter;

static BUSY: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
fn ps_json(script: &str) -> Result<Value, String> {
    let out = crate::winutil::powershell(script)?;
    let t = out.trim();
    if t.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(t).map_err(|e| format!("váratlan válasz: {e}: {}", t.chars().take(200).collect::<String>()))
}

#[tauri::command]
pub async fn dr_list() -> Result<Value, String> {
    #[cfg(windows)]
    {
        let script = r#"
$d = Get-CimInstance Win32_PnPSignedDriver | Where-Object { $_.DeviceName } | ForEach-Object {
  [pscustomobject]@{ n=$_.DeviceName; c=$_.DeviceClass; m=$_.Manufacturer; p=$_.DriverProviderName; v=$_.DriverVersion; d=$(if($_.DriverDate){$_.DriverDate.ToString('yyyy-MM-dd')}else{''}); inf=$_.InfName; id=$_.DeviceID; s=$_.IsSigned } }
$p = Get-CimInstance Win32_PnPEntity | Where-Object { $_.ConfigManagerErrorCode -ne 0 -and $_.ConfigManagerErrorCode -ne 22 } | ForEach-Object {
  [pscustomobject]@{ n=$(if($_.Name){$_.Name}else{$_.PNPDeviceID}); id=$_.PNPDeviceID; e=$_.ConfigManagerErrorCode; c=$_.PNPClass } }
$g = Get-CimInstance Win32_VideoController | ForEach-Object {
  [pscustomobject]@{ n=$_.Name; v=$_.DriverVersion; d=$(if($_.DriverDate){$_.DriverDate.ToString('yyyy-MM-dd')}else{''}); vendor=$_.AdapterCompatibility; pnp=$_.PNPDeviceID } }
@{ drivers=@($d); problems=@($p); gpus=@($g) } | ConvertTo-Json -Depth 4 -Compress
"#;
        tauri::async_runtime::spawn_blocking(move || ps_json(script)).await.map_err(|e| e.to_string())?
    }
    #[cfg(not(windows))]
    Ok(json!({ "drivers": [], "problems": [], "gpus": [] }))
}

/// driver frissítések keresése a Windows Update-ben (nem kell hozzá rendszergazda)
#[tauri::command]
pub async fn dr_check() -> Result<Value, String> {
    #[cfg(windows)]
    {
        let script = r#"
$s = New-Object -ComObject Microsoft.Update.Session
$s.ClientApplicationID = 'GlassHub'
$se = $s.CreateUpdateSearcher()
$se.Online = $true
try { $se.ServerSelection = 2; $r = $se.Search("IsInstalled=0 and Type='Driver' and IsHidden=0") }
catch { $se.ServerSelection = 0; $r = $se.Search("IsInstalled=0 and Type='Driver' and IsHidden=0") }
$o = foreach ($u in $r.Updates) {
  [pscustomobject]@{ id=$u.Identity.UpdateID; title=$u.Title; model=$u.DriverModel; maker=$u.DriverManufacturer; cls=$u.DriverClass;
    date=$(if($u.DriverVerDate){([datetime]$u.DriverVerDate).ToString('yyyy-MM-dd')}else{''}); size=[int64]$u.MaxDownloadSize; desc=$u.Description; hw=$u.DriverHardwareID }
}
@{ updates=@($o) } | ConvertTo-Json -Depth 4 -Compress
"#;
        tauri::async_runtime::spawn_blocking(move || ps_json(script)).await.map_err(|e| e.to_string())?.map_err(|e| format!("A Windows Update nem érhető el: {e}"))
    }
    #[cfg(target_os = "macos")]
    {
        // macOS: a rendszerfrissítések listája (a driverek a macOS részei)
        let out = tauri::async_runtime::spawn_blocking(|| std::process::Command::new("softwareupdate").arg("-l").output()).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
        let s = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
        let mut ups = Vec::new();
        let mut cur: Option<String> = None;
        for l in s.lines() {
            let l = l.trim();
            if let Some(x) = l.strip_prefix("* Label:") {
                cur = Some(x.trim().to_string());
            } else if let (Some(label), Some(t)) = (cur.take(), l.strip_prefix("Title:")) {
                ups.push(json!({ "id": label, "title": t.split(',').next().unwrap_or("").trim(), "maker": "Apple", "cls": "macOS", "size": 0 }));
            }
        }
        Ok(json!({ "updates": ups, "mac": true }))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    Ok(json!({ "updates": [] }))
}

/// a kiválasztott frissítések letöltése és telepítése rendszergazdaként; a haladás "dr-progress" eseményként jön
#[tauri::command]
pub async fn dr_install(app: tauri::AppHandle, ids: Vec<String>, restore_point: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        if ids.is_empty() {
            return Err("nincs kiválasztott frissítés".into());
        }
        if BUSY.swap(true, Ordering::SeqCst) {
            return Err("a telepítés már folyamatban van".into());
        }
        use crate::winutil::ps_quote as q;
        let dir = std::env::temp_dir().join("GlassHub");
        let _ = std::fs::create_dir_all(&dir);
        let out = dir.join("driver-progress.json");
        let _ = std::fs::remove_file(&out);
        let id_list = ids.iter().map(|i| q(i)).collect::<Vec<_>>().join(",");
        let script = format!(
            r#"$ids=@({id_list}); $out={out}; $rp=${rp}
function W($o) {{ $o | ConvertTo-Json -Compress -Depth 5 | Set-Content -Path $out -Encoding UTF8 }}
try {{
W @{{ step='prepare' }}
if ($rp) {{ W @{{ step='restore' }}; try {{ Enable-ComputerRestore -Drive "$env:SystemDrive\" -ErrorAction SilentlyContinue; Checkpoint-Computer -Description 'GlassDriver' -RestorePointType MODIFY_SETTINGS -ErrorAction Stop }} catch {{}} }}
W @{{ step='search' }}
$s = New-Object -ComObject Microsoft.Update.Session; $s.ClientApplicationID = 'GlassHub'
$se = $s.CreateUpdateSearcher(); $se.Online = $true
try {{ $se.ServerSelection = 2; $r = $se.Search("IsInstalled=0 and Type='Driver' and IsHidden=0") }} catch {{ $se.ServerSelection = 0; $r = $se.Search("IsInstalled=0 and Type='Driver' and IsHidden=0") }}
$sel = @(); foreach ($u in $r.Updates) {{ if ($ids -contains $u.Identity.UpdateID) {{ if (-not $u.EulaAccepted) {{ $u.AcceptEula() }}; $sel += $u }} }}
if ($sel.Count -eq 0) {{ W @{{ done=$true; error='A kiválasztott frissítések már nem érhetők el (talán közben települtek).' }}; exit 0 }}
$res = @()
for ($i = 0; $i -lt $sel.Count; $i++) {{
  $u = $sel[$i]; $one = New-Object -ComObject Microsoft.Update.UpdateColl; [void]$one.Add($u)
  W @{{ step='download'; i=$i+1; n=$sel.Count; title=$u.Title }}
  $d = $s.CreateUpdateDownloader(); $d.Updates = $one; [void]$d.Download()
  W @{{ step='install'; i=$i+1; n=$sel.Count; title=$u.Title }}
  $in = $s.CreateUpdateInstaller(); $in.Updates = $one; $ir = $in.Install()
  $res += @{{ id=$u.Identity.UpdateID; title=$u.Title; code=[int]$ir.ResultCode; reboot=[bool]$ir.RebootRequired }}
}}
W @{{ done=$true; results=$res }}
}} catch {{ W @{{ done=$true; error=$_.Exception.Message }} }}"#,
            out = q(&out.display().to_string()),
            rp = if restore_point { "true" } else { "false" }
        );
        if let Err(e) = crate::winutil::powershell_admin(&script, false) {
            BUSY.store(false, Ordering::SeqCst);
            return Err(e);
        }
        std::thread::spawn(move || {
            let start = std::time::Instant::now();
            let mut last = String::new();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(700));
                if let Ok(t) = std::fs::read_to_string(&out) {
                    let t = t.trim_start_matches('\u{feff}').trim().to_string();
                    if t != last && !t.is_empty() {
                        last = t.clone();
                        if let Ok(v) = serde_json::from_str::<Value>(&t) {
                            let done = v["done"].as_bool().unwrap_or(false);
                            let _ = app.emit("dr-progress", &v);
                            if done {
                                break;
                            }
                        }
                    }
                } else if start.elapsed().as_secs() > 120 && last.is_empty() {
                    let _ = app.emit("dr-progress", json!({ "done": true, "error": "a telepítő nem indult el" }));
                    break;
                }
                if start.elapsed().as_secs() > 3 * 3600 {
                    let _ = app.emit("dr-progress", json!({ "done": true, "error": "időtúllépés" }));
                    break;
                }
            }
            BUSY.store(false, Ordering::SeqCst);
        });
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (app, ids, restore_point);
        crate::hub::open_external("x-apple.systempreferences:com.apple.Software-Update-Settings.extension")
    }
}

fn default_backup_dir() -> PathBuf {
    let docs = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join("Documents");
    let d = chrono::Local::now().format("%Y-%m-%d_%H%M").to_string();
    docs.join("GlassDriver mentés").join(d)
}

/// az összes külső driver mentése egy mappába (pnputil /export-driver, rendszergazdaként)
#[tauri::command]
pub async fn dr_backup(dir: Option<String>) -> Result<String, String> {
    #[cfg(windows)]
    {
        let dir = dir.filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(default_backup_dir);
        let ds = dir.display().to_string();
        let script = format!("New-Item -ItemType Directory -Force -Path {d} | Out-Null; & pnputil.exe /export-driver * {d} | Out-Null; exit $LASTEXITCODE", d = crate::winutil::ps_quote(&ds));
        let code = tauri::async_runtime::spawn_blocking(move || crate::winutil::powershell_admin(&script, true)).await.map_err(|e| e.to_string())??;
        if code != 0 {
            return Err(format!("a mentés nem sikerült (kód {code})"));
        }
        Ok(ds)
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        Err("csak Windowson".into())
    }
}

/// driverek visszaállítása egy korábbi mentésből (pnputil /add-driver /subdirs /install)
#[tauri::command]
pub async fn dr_restore(dir: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        let script = format!("& pnputil.exe /add-driver (Join-Path {} '*.inf') /subdirs /install | Out-Null; if ($LASTEXITCODE -eq 3010) {{ exit 0 }}; exit $LASTEXITCODE", crate::winutil::ps_quote(&dir));
        let code = tauri::async_runtime::spawn_blocking(move || crate::winutil::powershell_admin(&script, true)).await.map_err(|e| e.to_string())??;
        // 259: nem volt mit frissíteni (minden driver naprakész)
        if code != 0 && code != 259 {
            return Err(format!("a visszaállítás nem sikerült teljesen (kód {code})"));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        Err("csak Windowson".into())
    }
}

#[tauri::command]
pub fn dr_default_backup_dir() -> String {
    default_backup_dir().parent().map(|p| p.display().to_string()).unwrap_or_default()
}

/// Eszközkezelő / Windows Update megnyitása
#[tauri::command]
pub fn dr_open(what: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        let r = match what.as_str() {
            "devmgmt" => crate::winutil::hidden(std::process::Command::new("mmc.exe").arg("devmgmt.msc")).spawn(),
            "wu" => std::process::Command::new("explorer.exe").arg("ms-settings:windowsupdate-optionalupdates").spawn(),
            "restore" => crate::winutil::hidden(&mut std::process::Command::new("rstrui.exe")).spawn(),
            _ => return Err("ismeretlen".into()),
        };
        r.map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = what;
        crate::hub::open_external("x-apple.systempreferences:com.apple.Software-Update-Settings.extension")
    }
}
#[tauri::command]
pub async fn dr_pick_dir(app: tauri::AppHandle) -> Option<String> {
    crate::winutil::pick_folder(&app, "Mappa kiválasztása").await
}
