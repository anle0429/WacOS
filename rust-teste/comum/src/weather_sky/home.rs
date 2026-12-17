//! Shared forecast for the home location shown in Weather and on the desktop.

use super::{forecast_path, Forecast};
use crate::windows::core::w;
use crate::windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use crate::windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

fn path() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Shell").join("tempo.json")
}

pub fn parse_cache(body: &[u8], place: &(String, String)) -> Option<Forecast> {
    let doc: Value = serde_json::from_slice(body.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(body)).ok()?;
    let forecast = Forecast::from_document(&doc)?;
    if let Some(saved) = doc.get("wacos_location") {
        if *saved != json!(place) {
            return None;
        }
    } else {
        // Old cache files only carry the nearest provider grid point.
        let (lat, lon) = forecast.observation.coordinates?;
        let dx = (lon - place.1.parse::<f64>().ok()? + 180.).rem_euclid(360.) - 180.;
        if (lat - place.0.parse::<f64>().ok()?).abs() > 0.5 || dx.abs() > 0.5 {
            return None;
        }
    }
    Some(forecast)
}

#[derive(Default)]
pub struct CacheWatch {
    modified: Option<SystemTime>,
    place: Option<(String, String)>,
}

impl CacheWatch {
    pub fn read_changed(&mut self, place: &(String, String)) -> Option<Forecast> {
        let cache = path();
        let modified = std::fs::metadata(&cache).and_then(|m| m.modified()).ok()?;
        if self.modified == Some(modified) && self.place.as_ref() == Some(place) {
            return None;
        }
        let body = std::fs::read(cache).ok()?;
        self.modified = Some(modified);
        self.place = Some(place.clone());
        parse_cache(&body, place)
    }
}

struct RefreshLock(HANDLE);

impl RefreshLock {
    fn acquire() -> Option<Self> {
        // Only background workers wait here. Always read again after taking
        // the lock so concurrent app and Shell refreshes share one response.
        let handle = unsafe { CreateMutexW(None, false, w!("Local\\WacOS_HomeWeather")) }.ok()?;
        let wait = unsafe { WaitForSingleObject(handle, 30_000) };
        if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
            Some(Self(handle))
        } else {
            unsafe { let _ = CloseHandle(handle); }
            None
        }
    }
}

impl Drop for RefreshLock {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

/// Refresh the on-disk home forecast. Keep the previous snapshot on failure.
pub fn refresh(place: &(String, String)) -> bool {
    let Some(_lock) = RefreshLock::acquire() else { return false };
    let cache = path();
    let recent = std::fs::metadata(&cache).and_then(|m| m.modified()).ok()
        .and_then(|t| t.elapsed().ok()).is_some_and(|age| age < Duration::from_secs(600));
    if recent && std::fs::read(&cache).ok().is_some_and(|body| {
        parse_cache(&body, place).is_some_and(|forecast| forecast.days.len() >= 10)
    }) {
        return true;
    }
    let query = forecast_path(&place.0, &place.1, 10);
    let Some(body) = crate::rede::get("api.open-meteo.com", &query, "SequoiaClima/1.0", 512 * 1024) else {
        return false;
    };
    let Ok(mut doc) = serde_json::from_slice::<Value>(&body) else { return false };
    if Forecast::from_document(&doc).is_none() {
        return false;
    }
    doc["wacos_location"] = json!(place);
    if let Some(parent) = cache.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    serde_json::to_vec(&doc).ok().is_some_and(|bytes| {
        crate::ajustes::gravar_texto_atomico_sem_trava(&cache, &bytes).is_ok()
    })
}
