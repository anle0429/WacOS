//! Clima (src\clima\main.cpp): cidades à esquerda, o tempo da escolhida sobre a cor do céu (Open-Meteo, sem chave).
//! Cidades em %APPDATA%\Shell\clima.txt; o "Meu Local" vem dos Ajustes (tempoCidade/Lat/Lon).
#![windows_subsystem = "windows"]

use std::f64::consts::PI;
use std::time::Instant;

use comum::app2d::{self, *};
use comum::windows::Win32::Foundation::*;
use comum::windows::Win32::Graphics::Direct2D::Common::*;
use comum::windows::Win32::Graphics::Direct2D::*;
use comum::windows::Win32::Graphics::DirectWrite::*;
use comum::windows::Win32::Graphics::Gdi::HDC;
use comum::windows::Win32::System::Time::*;
use comum::windows::Win32::UI::Input::KeyboardAndMouse::*;
use comum::windows::Win32::UI::WindowsAndMessaging::*;
use comum::*;
use comum::weather_sky::{self, Forecast as Wx, Report, Scene, Symbol};

mod clock;
mod frame_clock;
mod overlay;
mod sky;
#[cfg(feature = "weather-preview")]
mod preview;

const SB_W: f32 = 230.0;
const WM_DATA: u32 = WM_APP + 5;
const WM_LISTA: u32 = WM_APP + 6; // várias cidades com o mesmo nome (Vec<(String, Place)>)
const WM_FIELDLOST: u32 = WM_APP + 77;
const TIMER_FORECAST: usize = 1;
const TIMER_SKY: usize = 2;
const TIMER_HOME_CACHE: usize = 3;

#[derive(Clone, Default)]
struct Place {
    name: String,
    lat: String,
    lon: String,
    wx: Wx,
    pending: Option<usize>,
}
#[derive(Clone, Copy)]
struct Hit {
    kind: i32,
    arg: i32,
    r: RectF,
}

#[derive(Default)]
struct App {
    side: bool,
    places: Vec<Place>,
    sel: i32,
    file: std::path::PathBuf,
    status: String,
    meu_local: bool,
    /// (região e país, lugar) à espera da escolha; vazio = sem lista
    achados: Vec<(String, Place)>,
    achado: usize,
    hits: Vec<Hit>,
    g_scroll: f32,
    g_total: f32,
    next_request: usize,
    home_cache: weather_sky::home::CacheWatch,
    last_timer_probe: Option<Instant>,
    sky: sky::Sky,
    overlay: Option<overlay::Overlay>,
    compact: bool,
    tf: std::collections::HashMap<&'static str, IDWriteTextFormat>,
}
impl App {
    /// A replacement in the same list slot is also a new forecast.
    fn select_place(&mut self, index: i32) {
        self.sel = index;
        self.g_scroll = 0.;
        self.g_total = 0.;
        self.overlay = None;
    }
}

static A: Global<Option<App>> = Global::new(None);
fn a() -> &'static mut App {
    A.get().as_mut().unwrap()
}
fn tf(n: &str) -> &'static IDWriteTextFormat {
    &a().tf[n]
}
fn hit(kind: i32, arg: i32, r: RectF) {
    a().hits.push(Hit { kind, arg, r });
}

// Only the geocoding response uses the old, flat numeric fields.
fn number(s: &str, key: &str) -> f64 {
    let k = format!("\"{key}\":");
    let Some(p) = s.find(&k) else { return f64::NAN };
    let r = s[p + k.len()..].trim_start();
    if r.starts_with("null") {
        return f64::NAN;
    }
    let fim = r.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e' || c == 'E' || c == '+')).unwrap_or(r.len());
    r[..fim].parse().unwrap_or(f64::NAN)
}
fn accept_forecast(places: &mut [Place], request: usize, forecast: Wx) {
    // The user may reorder or remove a city while its request is in flight.
    if let Some(p) = places.iter_mut().find(|p| p.pending == Some(request)) {
        p.pending = None;
        if forecast.ok {
            p.wx = forecast;
        }
    }
}

fn sync_home_cache() -> bool {
    #[cfg(feature = "weather-preview")]
    if preview::active().is_some() {
        return false;
    }
    let app = a();
    let Some(place) = app.places.first_mut() else { return false };
    let coordinates = (place.lat.clone(), place.lon.clone());
    let Some(forecast) = app.home_cache.read_changed(&coordinates) else { return false };
    place.wx = forecast;
    true
}

fn fetch(i: usize) {
    #[cfg(feature = "weather-preview")]
    if preview::active().is_some() {
        return;
    }
    let app = a();
    let p = &mut app.places[i];
    if p.pending.is_some() {
        return;
    }
    let request = app.next_request;
    app.next_request = (request + 1) % usize::MAX;
    p.pending = Some(request);
    let (lat, lon) = (p.lat.clone(), p.lon.clone());
    let h = wnd().0 as usize;
    std::thread::spawn(move || {
        let w = if i == 0 {
            weather_sky::home::refresh(&(lat, lon));
            Wx::default()
        } else {
            let path = weather_sky::forecast_path(&lat, &lon, 10);
            let body = rede::get("api.open-meteo.com", &path, "SequoiaClima/1.0", 512 * 1024).unwrap_or_default();
            Wx::parse(&String::from_utf8_lossy(&body)).unwrap_or_default()
        };
        let p = Box::into_raw(Box::new(w));
        unsafe {
            if PostMessageW(HWND(h as *mut _), WM_DATA, WPARAM(request), LPARAM(p as isize)).is_err() {
                drop(Box::from_raw(p));
            }
        }
    });
}

fn save() {
    let mut out = vec!["# Cidades do Clima (nome, latitude, longitude); a primeira vem dos Ajustes".to_string()];
    for p in a().places.iter().skip(1) {
        out.push(format!("C\t{}\t{}\t{}", esc(&p.name), p.lat, p.lon));
    }
    write_lines(&a().file, &out);
}
fn set_my_place(i: usize) {
    let p = a().places[i].clone();
    set_app_setting("tempoCidade", &p.name);
    set_app_setting("tempoLat", &p.lat);
    set_app_setting("tempoLon", &p.lon);
    a().places[0].pending = None;
    a().home_cache = weather_sky::home::CacheWatch::default();
    sync_home_cache();
    fetch(0);
}
/// cidade::Padrao: a do fuso do Windows
fn cidade_padrao() -> (String, String, String) {
    const T: [(&str, &str, &str, &str); 52] = [
        ("E. South America Standard Time", "Campinas", "-22.9056", "-47.0608"),
        ("SA Eastern Standard Time", "Fortaleza", "-3.7319", "-38.5267"),
        ("Bahia Standard Time", "Salvador", "-12.9777", "-38.5016"),
        ("Tocantins Standard Time", "Palmas", "-10.1844", "-48.3336"),
        ("SA Western Standard Time", "Manaus", "-3.1190", "-60.0217"),
        ("Central Brazilian Standard Time", "Cuiabá", "-15.6014", "-56.0979"),
        ("Argentina Standard Time", "Buenos Aires", "-34.6037", "-58.3816"),
        ("Pacific SA Standard Time", "Santiago", "-33.4489", "-70.6693"),
        ("SA Pacific Standard Time", "Bogotá", "4.7110", "-74.0721"),
        ("Venezuela Standard Time", "Caracas", "10.4806", "-66.9036"),
        ("Central Standard Time (Mexico)", "Ciudad de México", "19.4326", "-99.1332"),
        ("Eastern Standard Time", "New York", "40.7128", "-74.0060"),
        ("Central Standard Time", "Chicago", "41.8781", "-87.6298"),
        ("Mountain Standard Time", "Denver", "39.7392", "-104.9903"),
        ("US Mountain Standard Time", "Phoenix", "33.4484", "-112.0740"),
        ("Pacific Standard Time", "Los Angeles", "34.0522", "-118.2437"),
        ("Alaskan Standard Time", "Anchorage", "61.2181", "-149.9003"),
        ("Hawaiian Standard Time", "Honolulu", "21.3069", "-157.8583"),
        ("Atlantic Standard Time", "Halifax", "44.6488", "-63.5752"),
        ("GMT Standard Time", "London", "51.5072", "-0.1276"),
        ("Greenwich Standard Time", "Reykjavík", "64.1466", "-21.9426"),
        ("W. Europe Standard Time", "Berlin", "52.5200", "13.4050"),
        ("Romance Standard Time", "Paris", "48.8566", "2.3522"),
        ("Central Europe Standard Time", "Budapest", "47.4979", "19.0402"),
        ("Central European Standard Time", "Warszawa", "52.2297", "21.0122"),
        ("GTB Standard Time", "Athens", "37.9838", "23.7275"),
        ("FLE Standard Time", "Kyiv", "50.4501", "30.5234"),
        ("E. Europe Standard Time", "Chișinău", "47.0105", "28.8638"),
        ("Turkey Standard Time", "İstanbul", "41.0082", "28.9784"),
        ("Russian Standard Time", "Moscow", "55.7558", "37.6173"),
        ("Israel Standard Time", "Jerusalem", "31.7683", "35.2137"),
        ("Egypt Standard Time", "Cairo", "30.0444", "31.2357"),
        ("South Africa Standard Time", "Johannesburg", "-26.2041", "28.0473"),
        ("W. Central Africa Standard Time", "Lagos", "6.5244", "3.3792"),
        ("E. Africa Standard Time", "Nairobi", "-1.2921", "36.8219"),
        ("Arab Standard Time", "Riyadh", "24.7136", "46.6753"),
        ("Arabian Standard Time", "Dubai", "25.2048", "55.2708"),
        ("Iran Standard Time", "Tehran", "35.6892", "51.3890"),
        ("Pakistan Standard Time", "Karachi", "24.8607", "67.0011"),
        ("India Standard Time", "Mumbai", "19.0760", "72.8777"),
        ("Bangladesh Standard Time", "Dhaka", "23.8103", "90.4125"),
        ("SE Asia Standard Time", "Bangkok", "13.7563", "100.5018"),
        ("Singapore Standard Time", "Singapore", "1.3521", "103.8198"),
        ("China Standard Time", "Beijing", "39.9042", "116.4074"),
        ("Taipei Standard Time", "Taipei", "25.0330", "121.5654"),
        ("Korea Standard Time", "Seoul", "37.5665", "126.9780"),
        ("Tokyo Standard Time", "Tokyo", "35.6762", "139.6503"),
        ("W. Australia Standard Time", "Perth", "-31.9505", "115.8605"),
        ("AUS Eastern Standard Time", "Sydney", "-33.8688", "151.2093"),
        ("E. Australia Standard Time", "Brisbane", "-27.4698", "153.0251"),
        ("New Zealand Standard Time", "Auckland", "-36.8485", "174.7633"),
        ("UTC", "London", "51.5072", "-0.1276"),
    ];
    let mut d = DYNAMIC_TIME_ZONE_INFORMATION::default();
    let r = unsafe { GetDynamicTimeZoneInformation(&mut d) };
    if r != u32::MAX {
        let k = from_w(&d.TimeZoneKeyName);
        if let Some(t) = T.iter().find(|t| t.0 == k) {
            return (t.1.into(), t.2.into(), t.3.into());
        }
    }
    ("London".into(), "51.5072".into(), "-0.1276".into())
}
fn load() {
    let a = a();
    a.places.clear();
    let (n, la, lo) = cidade_padrao();
    let m = ajustes::ler_padrao();
    let g = |k: &str, d: &str| m.get(k).cloned().unwrap_or_else(|| d.to_string());
    a.places.push(Place { name: g("tempoCidade", &n), lat: g("tempoLat", &la), lon: g("tempoLon", &lo), ..Default::default() });
    for l in read_lines(&a.file) {
        let f = split(&l);
        if f.len() >= 4 && f[0] == "C" {
            a.places.push(Place { name: unesc(&f[1]), lat: f[2].clone(), lon: f[3].clone(), ..Default::default() });
        }
    }
}
fn parse_coord_pair(s: &str, require_decimal: bool) -> Option<(f64, f64)> {
    let norm = s.replace('，', ",");
    let parts: Vec<&str> = if norm.contains(',') {
        norm.split(',').map(str::trim).filter(|p| !p.is_empty()).collect()
    } else {
        norm.split_whitespace().collect()
    };
    if parts.len() != 2 {
        return None;
    }
    if require_decimal && !parts[0].contains('.') && !parts[1].contains('.') {
        return None;
    }
    let lat: f64 = parts[0].parse().ok()?;
    let lon: f64 = parts[1].parse().ok()?;
    if !lat.is_finite() || !lon.is_finite() || !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    Some((lat, lon))
}
fn parse_manual_coords(q: &str) -> Option<(String, String, String)> {
    let trimmed = q.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((la, lo)) = parse_coord_pair(trimmed, false) {
        let lat = format!("{la:.4}");
        let lon = format!("{lo:.4}");
        return Some((format!("{lat}, {lon}"), lat, lon));
    }
    let norm = trimmed.replace('，', ",").replace('：', ":");
    if let Some((left, right)) = norm.rsplit_once(':') {
        if let Some((la, lo)) = parse_coord_pair(right.trim(), false) {
            let name = left.trim().trim_matches(|c| matches!(c, ',' | '-' | '|')).trim();
            let lat = format!("{la:.4}");
            let lon = format!("{lo:.4}");
            let label = if name.is_empty() { format!("{lat}, {lon}") } else { name.to_string() };
            return Some((label, lat, lon));
        }
    }
    let tokens: Vec<&str> = norm.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()).collect();
    if tokens.len() >= 3 {
        let n = tokens.len();
        let tail = format!("{} {}", tokens[n - 2], tokens[n - 1]);
        if let Some((la, lo)) = parse_coord_pair(&tail, true) {
            let name = tokens[..n - 2].join(" ");
            let name = name.trim().trim_matches(|c| matches!(c, ',' | ':' | '-' | '|')).trim();
            let lat = format!("{la:.4}");
            let lon = format!("{lo:.4}");
            let label = if name.is_empty() { format!("{lat}, {lon}") } else { name.to_string() };
            return Some((label, lat, lon));
        }
    }
    None
}
fn search(q: String) {
    if q.is_empty() {
        return;
    }
    if let Some((name, lat, lon)) = parse_manual_coords(&q) {
        let h = wnd().0 as usize;
        let ptr = Box::into_raw(Box::new(Place { name, lat, lon, ..Default::default() }));
        unsafe {
            if PostMessageW(HWND(h as *mut _), WM_DATA, WPARAM(usize::MAX), LPARAM(ptr as isize)).is_err() {
                drop(Box::from_raw(ptr));
            }
        }
        return;
    }
    a().status = tr("Procurando…");
    invalidate();
    let h = wnd().0 as usize;
    std::thread::spawn(move || {
        let path = format!("/v1/search?count=10&language={}&name={}", idioma::code(), rede::url_encode(&q));
        let mut v = achados(&String::from_utf8_lossy(&rede::get("geocoding-api.open-meteo.com", &path, "SequoiaClima/1.0", 512 * 1024).unwrap_or_default()));
        if v.len() > 1 {
            postar(h, WM_LISTA, 0, v);
        } else {
            postar(h, WM_DATA, usize::MAX, v.pop().map(|x| x.1).unwrap_or_default());
        }
    });
}
/// entrega `v` à janela numa caixa; quem recebe a mensagem é o dono
fn postar<T>(h: usize, m: u32, w: usize, v: T) {
    let ptr = Box::into_raw(Box::new(v));
    unsafe {
        if PostMessageW(HWND(h as *mut _), m, WPARAM(w), LPARAM(ptr as isize)).is_err() {
            drop(Box::from_raw(ptr));
        }
    }
}
/// os objetos de "results":[…] (chaves dentro de textos não contam)
fn objetos(j: &str) -> Vec<&str> {
    let Some(p) = j.find("\"results\":[") else { return Vec::new() };
    let (mut v, mut nivel, mut ini, mut texto, mut escape) = (Vec::new(), 0, 0, false, false);
    for (i, c) in j.bytes().enumerate().skip(p + 11) {
        if texto {
            texto = escape || c != b'"';
            escape = !escape && c == b'\\';
            continue;
        }
        match c {
            b'"' => texto = true,
            b'{' => {
                if nivel == 0 {
                    ini = i;
                }
                nivel += 1;
            }
            b'}' if nivel > 0 => {
                nivel -= 1;
                if nivel == 0 {
                    v.push(&j[ini..=i]);
                }
            }
            b']' if nivel == 0 => break,
            _ => {}
        }
    }
    v
}
/// (região e país, lugar) de cada resultado do geocoder
fn achados(j: &str) -> Vec<(String, Place)> {
    objetos(j)
        .into_iter()
        .filter_map(|o| {
            let (la, lo, nome) = (number(o, "latitude"), number(o, "longitude"), rede::json_field(o, "name"));
            if la.is_nan() || lo.is_nan() || nome.is_empty() {
                return None;
            }
            let onde: Vec<String> = ["admin1", "country"].iter().map(|k| rede::json_field(o, k)).filter(|s| !s.is_empty()).collect();
            Some((onde.join(", "), Place { name: nome, lat: format!("{la:.4}"), lon: format!("{lo:.4}"), ..Default::default() }))
        })
        .collect()
}
#[cfg(test)]
mod testes_busca {
    use super::achados;
    #[test]
    fn resultados_do_geocoder() {
        let j = r#"{"results":[{"name":"Mansoûra","latitude":34.86158,"longitude":-1.33935,"admin1":"Tlemcen Province","country":"Algeria","postcodes":["13000"]},{"name":"A } {","latitude":31.0,"longitude":31.0,"country":"Egypt"},{"name":"sem ponto"}],"generationtime_ms":0.1}"#;
        let v = achados(j);
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].0.as_str(), v[0].1.name.as_str(), v[0].1.lat.as_str()), ("Tlemcen Province, Algeria", "Mansoûra", "34.8616"));
        assert_eq!((v[1].0.as_str(), v[1].1.name.as_str()), ("Egypt", "A } {"));
        assert!(achados("{\"generationtime_ms\":0.1}").is_empty());
    }
}
/// a escolhida volta pelo WM_DATA, como se a busca só tivesse achado ela
fn escolher(i: usize) {
    if i < a().achados.len() {
        let p = a().achados.swap_remove(i).1;
        a().achados.clear();
        postar(wnd().0 as usize, WM_DATA, usize::MAX, p);
        invalidate();
    }
}
fn fechar_lista() {
    if !a().achados.is_empty() {
        a().achados.clear();
        a().meu_local = false;
        invalidate();
    }
}
/// a lista de escolha no lugar dos cartões
// ponytail: sem rolagem; as 10 linhas cabem numa janela de 590 pt, as de baixo ficam cortadas numa menor
fn lista(top: f32, x0: f32, x1: f32, text_c: Cor, gray: Cor) {
    for (i, (onde, p)) in a().achados.iter().enumerate() {
        let r = rf(x0, top + 48.0 * i as f32, x1, top + 48.0 * i as f32 + 44.0);
        let sel = i == a().achado;
        if sel {
            fill(r, rgb(10, 132, 255, 1.0), 10.0);
        }
        let white = rgb(255, 255, 255, 1.0);
        text(&p.name, tf("side"), rf(r.left + 12.0, r.top + 3.0, r.right - 8.0, r.top + 24.0), if sel { white } else { text_c });
        text(onde, tf("small"), rf(r.left + 12.0, r.top + 24.0, r.right - 8.0, r.bottom - 2.0), if sel { white } else { gray });
        hit(4, i as i32, r);
    }
}

fn cond_text(c: i32) -> String {
    #[cfg(feature = "weather-preview")]
    if let Some(label) = preview::active().and_then(|p| p.label.as_ref()) {
        return label.clone();
    }
    tr(match Report::from_code(c).symbol() {
        Symbol::Clear => "Céu Limpo",
        Symbol::MostlyClear | Symbol::Partial => "Parcialmente Nublado",
        Symbol::Overcast => "Nublado",
        Symbol::Fog => "Neblina",
        Symbol::Drizzle => "Garoa",
        Symbol::Rain => "Chuva",
        Symbol::HeavyRain => "Chuva Forte",
        Symbol::FreezingRain => "Chuva Congelada",
        Symbol::Snow => "Neve",
        Symbol::Thunder => "Tempestade",
        Symbol::Unknown => return String::new(),
    })
}

fn forecast_icon(code: i32, day: bool, r: RectF) {
    use weather_sky::icon::{draw_icon_ink, icon_of};
    let cx = (r.left + r.right) * 0.5;
    let cy = (r.top + r.bottom) * 0.5;
    draw_icon_ink(rt(), br(), icon_of(code, day), cx, cy, 22.0, false, rgb(255, 255, 255, 1.0));
}

fn gm(unix: f64, off: i64) -> (i64, i64, i64) {
    let t = unix as i64 + off;
    let s = t.rem_euclid(86400);
    let wd = (t.div_euclid(86400) + 4).rem_euclid(7); // 1970-01-01 foi quinta-feira
    (s / 3600, s / 60 % 60, wd)
}
fn hour_of(u: f64, off: i64) -> String {
    gm(u, off).0.to_string()
}
fn hm_of(value: Option<f64>, off: i64) -> String {
    let Some(u) = value else { return "—".into() };
    let (h, m, _) = gm(u, off);
    format!("{h}:{m:02}")
}
fn wday_of(u: f64, off: i64) -> i32 {
    gm(u, off).2 as i32
}
/// a temperatura na unidade escolhida (lida uma vez: trocar nos Ajustes vale ao abrir o Tempo de novo; issues #247 e #264)
fn unidade_f() -> bool {
    static F: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *F.get_or_init(|| comum::temperatura::fahrenheit(ajustes::ler_padrao().get("temperatura").map(String::as_str).unwrap_or("auto")))
}
fn tf_(c: f32) -> f32 {
    comum::temperatura::mostra(c, unidade_f())
}
fn graus(v: f32) -> String {
    format!("{}°", tf_(v).round() as i32)
}
fn grad_fill(r: RectF, a_: Cor, b: Cor, p0: Ponto, p1: Ponto, rad: f32) {
    unsafe {
        if let Some(lg) = linear(app2d::rt(), &[(0.0, a_), (1.0, b)], p0, p1) {
            if rad > 0.0 {
                app2d::rt().FillRoundedRectangle(&rr(r, rad, rad), &lg);
            } else {
                app2d::rt().FillRectangle(&r, &lg);
            }
        }
    }
}
fn invalidate() {
    a().overlay = None;
    app2d::invalidate();
}

fn watch_sky(h: HWND) {
    if a().sky.watch(h) {
        a().overlay = None;
    }
}

fn sky_button(area: RectF) {
    fill(area, rgb(22, 44, 73, 0.38), 18.0);
    stroke_rect(area, rgb(255, 255, 255, 0.28), 18.0, 0.75);
}
fn glass_card(r: RectF) {
    fill(r, rgb(25, 47, 79, 0.41), 18.0);
    stroke_rect(rf(r.left + 0.25, r.top + 0.25, r.right - 0.25, r.bottom - 0.25), rgb(255, 255, 255, 0.20), 17.75, 0.5);
}
fn card_head(r: RectF, t: &str) {
    text(t, tf("hdr"), rf(r.left + 14.0, r.top + 8.0, r.right - 10.0, r.top + 24.0), rgb(255, 255, 255, 0.80));
}
fn sensacao(w: &Wx) -> String {
    let Some(feels) = w.feels else { return String::new() };
    if feels < w.temp - 1.0 {
        tr("O vento deixa mais frio do que a temperatura real.")
    } else if feels > w.temp + 1.0 {
        tr("A umidade deixa mais quente do que a temperatura real.")
    } else {
        tr("Parecida com a temperatura real.")
    }
}
fn now_unix() -> f64 {
    #[cfg(feature = "weather-preview")]
    if let Some(p) = preview::active() {
        return p.utc;
    }
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn city_card(i: usize, r: RectF, golden: bool, dark: bool, text_c: Cor, gray: Cor) {
    let p = a().places[i].clone();
    let white = rgb(255, 255, 255, 1.0);
    let dim = rgb(255, 255, 255, if golden { 0.72 } else { 0.7 });
    let rad = if golden { 14.0 } else { 12.0 };
    if p.wx.ok {
        let (c0, c1) = Scene::resolve(&p.wx.observation, now_unix()).colors();
        grad_fill(r, c0, c1, pt(r.left, r.top), pt(r.right, r.bottom), rad);
    } else if golden {
        fill(r, if dark { rgb(255, 255, 255, 0.08) } else { rgb(0, 0, 0, 0.05) }, rad);
    } else {
        fill(r, if dark { rgb(58, 58, 60, 1.0) } else { white }, rad);
    }
    if i as i32 == a().sel {
        let c = if golden && semaforo::aqua() { rgb(0, 136, 255, 1.0) } else { rgb(10, 132, 255, 1.0) };
        if golden {
            stroke_rect(rf(r.left + 1.0, r.top + 1.0, r.right - 1.0, r.bottom - 1.0), c, 13.0, 2.0);
        } else {
            stroke_rect(r, c, 12.0, 2.5);
        }
    }
    let tc = if p.wx.ok { white } else { text_c };
    let tdim = if p.wx.ok { dim } else { gray };
    text(&if i == 0 { tr("Meu Local") } else { p.name.clone() }, tf("side"), rf(r.left + 12.0, r.top + 8.0, r.right - 60.0, r.top + 30.0), tc);
    if i == 0 {
        text(&p.name, tf("small"), rf(r.left + 12.0, r.top + 28.0, r.right - 60.0, r.top + 46.0), tdim);
    }
    if p.wx.ok {
        text(&cond_text(p.wx.code), tf("small"), rf(r.left + 12.0, r.bottom - 24.0, r.right - 60.0, r.bottom - 6.0), dim);
        let x0 = if golden { 80.0 } else { 70.0 };
        text(&graus(p.wx.temp), tf("sidetemp"), rf(r.right - x0, r.top + 4.0, r.right - if golden { 12.0 } else { 10.0 }, r.top + 44.0), white);
    }
    hit(1, i as i32, r);
}

// A resize or sidebar toggle can turn two columns into a stack. Clamp
// against the new layout before capturing its text into the overlay.
fn scroll_offset(requested: f32, total: f32, height: f32) -> f32 {
    requested.clamp(0.0, (total - height).max(0.0))
}
fn layout_scroll(total: f32, height: f32) -> f32 {
    let app = a();
    app.g_total = total;
    app.g_scroll = scroll_offset(app.g_scroll, total, height);
    app.g_scroll
}

fn paint_golden(layout: overlay::Layout, full: bool) {
    a().hits.clear();
    let sz = size();
    let white = rgb(255, 255, 255, 1.0);
    let dim = rgb(255, 255, 255, 0.84);
    let side = a().side;
    let sbg = layout.left;
    let sel = a().sel;
    let have = sel >= 0 && (sel as usize) < a().places.len();
    let pl = if have { a().places[sel as usize].clone() } else { Place::default() };
    if !side {
        // a faixa dos três botões (79 pt) só existe com eles à esquerda: com semaforos_direita=1 o botão volta à margem
        let lx = comum::semaforo::faixa_esq() + 5.0;
        let tb = rf(lx, 8.0, lx + 36.0, 44.0);
        sky_button(tb);
        icon_sidebar(pt(lx + 18.0, 26.0), white);
        bar_button(tb);
        hit(3, 0, tb);
    } else {
        let dark = dark();
        let text_c = if dark { rgb(245, 245, 247, 1.0) } else { rgb(29, 29, 31, 1.0) };
        let gray = if dark { rgb(152, 152, 157, 1.0) } else { rgb(134, 134, 139, 1.0) };
        fill(rf(0.0, 0.0, sbg, sz.height), sidebar_color(), 0.0);
        fill(rf(sbg - 0.5, 0.0, sbg, sz.height), if dark { rgb(0, 0, 0, 0.5) } else { rgb(0, 0, 0, 0.12) }, 0.0);
        let tb = rf(226.0, 8.0, 262.0, 44.0);
        glass_button(tb, dark, false);
        icon_sidebar(pt(244.0, 26.0), text_c);
        bar_button(tb);
        hit(3, 0, tb);
        let sr = rf(9.0, 63.0, 262.0, 97.0);
        glass_field(sr, dark);
        icon_search(pt(27.0, 80.0), gray, 0.9);
        if app2d::s().field.h.0.is_null() {
            text(&tr("Buscar"), tf("searchg"), rf(40.0, sr.top, sr.right - 10.0, sr.bottom), gray);
        }
        hit(2, 0, sr);
        let mut y = 108.0;
        push_clip(rf(0.0, 100.0, sbg, sz.height));
        if a().achados.is_empty() {
            for i in 0..a().places.len() {
                city_card(i, rf(9.0, y, 262.0, y + 70.0), true, dark, text_c, gray);
                y += 76.0;
            }
        } else {
            lista(y, 9.0, 262.0, text_c, gray);
        }
        pop_clip();
        if !a().status.is_empty() {
            text(&a().status.clone(), tf("small"), rf(12.0, sz.height - 30.0, sbg - 10.0, sz.height - 8.0), gray);
        }
    }
    let add_x = if side { 297.0 } else { comum::semaforo::faixa_esq() + 67.0 };
    let add = rf(add_x - 18.0, 8.0, add_x + 18.0, 44.0);
    sky_button(add);
    icon_plus(pt(add_x, 26.0), white, 7.0);
    hit(2, 0, add);
    bar_button(add);
    if !have || sz.width - sbg < 310.0 {
        return;
    }
    let x0c = sbg;
    let cx = (sbg + sz.width) / 2.0;
    if !pl.wx.ok {
        text(&if pl.pending.is_some() { tr("Carregando…") } else { tr("Sem conexão com o serviço do tempo.") }, tf("condg"), rf(x0c, 0.0, sz.width, sz.height), white);
        return;
    }
    let w = &pl.wx;
    let gw = (sz.width - x0c - 24.0).min(622.0);
    let stacked = gw < 580.0;
    let rows = w.days.len().min(10) as f32;
    let top = 266.0;
    let cards_top = if stacked { top + 157.0 } else { top };
    let daily_top = cards_top + 157.0 + if stacked { 316.0 } else { 0.0 };
    let daily_h = 38.0 + rows * 42.0;
    let content = (daily_top + daily_h).max(cards_top + 457.0);
    let offset = layout_scroll(content + 20.0, sz.height);
    let oy = if full { 0.0 } else { -offset };
    if !full { layout.shade(offset); }
    push_clip(rf(x0c, layout.top, sz.width, if full { a().g_total } else { sz.height }));
    text(&if sel == 0 { tr("Meu Local") } else { pl.name.clone() }, tf("cityg"), rf(x0c, oy + 94.0, sz.width, oy + 120.0), white);
    text(&format!(" {}", graus(w.temp)), tf("tempg"), rf(x0c, oy + 118.0, sz.width, oy + 182.0), white);
    text(&cond_text(w.code), tf("condg"), rf(x0c, oy + 177.0, sz.width, oy + 195.0), white);
    if let Some(d0) = w.days.first() {
        text(&cf!(tr("Máx.: %d°  Mín.: %d°"), tf_(d0.hi).round() as i32, tf_(d0.lo).round() as i32), tf("condg"), rf(x0c, oy + 194.0, sz.width, oy + 212.0), white);
    }
    let x0 = cx - gw / 2.0;
    let y0 = oy + top;
    let sm = if stacked { (gw - 16.0) / 2.0 } else { (gw - 336.0) / 2.0 };
    let wide_x = if stacked { x0 } else { x0 + 2.0 * sm + 32.0 };
    let wide_w = x0 + gw - wide_x;
    let cards_y = oy + cards_top;
    let c1 = rf(x0, cards_y, x0 + sm, cards_y + 141.0);
    let c2 = rf(x0 + sm + 16.0, cards_y, x0 + 2.0 * sm + 16.0, cards_y + 141.0);
    let c3 = rf(wide_x, y0, wide_x + wide_w, y0 + 141.0);
    glass_card(c1);
    card_head(c1, &tr("SENSAÇÃO"));
    text(&w.feels.map(graus).unwrap_or_else(|| "—".into()), tf("bigg"), rf(c1.left + 14.0, c1.top + 28.0, c1.right, c1.top + 62.0), white);
    text_opt(&sensacao(w), tf("smallw"), rf(c1.left + 14.0, c1.top + 66.0, c1.right - 12.0, c1.bottom - 8.0), white, D2D1_DRAW_TEXT_OPTIONS_CLIP);
    glass_card(c2);
    card_head(c2, &tr("VENTO"));
    {
        let c = pt((c2.left + c2.right) / 2.0, c2.top + 82.0);
        for k in 0..72 {
            let an = k as f64 * PI / 36.0;
            let r0 = if k % 18 == 0 { 36.0 } else { 40.0 };
            let (s, co) = (an.sin() as f32, an.cos() as f32);
            line(pt(c.x + s * r0, c.y - co * r0), pt(c.x + s * 44.0, c.y - co * 44.0), rgb(255, 255, 255, 0.35), 0.8);
        }
        for k in 0..4 {
            let an = k as f64 * PI / 2.0;
            let (s, co) = (an.sin() as f32 * 30.0, an.cos() as f32 * 30.0);
            text(idioma::compass(k), tf("hdr"), rf(c.x + s - 8.0, c.y - co - 8.0, c.x + s + 8.0, c.y - co + 8.0), white);
        }
        text(&w.observation.wind_kmh.map(|v| (v.round() as i32).to_string()).unwrap_or_else(|| "—".into()), tf("condtitle"), rf(c.x - 20.0, c.y - 12.0, c.x + 20.0, c.y + 6.0), white);
        text("km/h", tf("hdr"), rf(c.x - 20.0, c.y + 3.0, c.x + 20.0, c.y + 15.0), white);
    }
    glass_card(c3);
    text(&tr("Condições"), tf("condtitle"), rf(c3.left + 14.0, c3.top + 10.0, c3.right, c3.top + 28.0), white);
    text(&if unidade_f() { tr("Temperatura (°C)").replace("°C", "°F") } else { tr("Temperatura (°C)") }, tf("hdr"), rf(c3.left + 14.0, c3.top + 26.0, c3.right, c3.top + 40.0), dim);
    {
        let now = now_unix();
        let start = w.hours.iter().rposition(|h| h.t <= now).unwrap_or(0);
        let n = 6.min(w.hours.len().saturating_sub(start));
        let cw = (c3.right - c3.left - 16.0) / 6.0;
        for k in 0..n {
            let hh = &w.hours[start + k];
            let x = c3.left + 8.0 + k as f32 * cw;
            text(&if k == 0 { tr("Agora") } else { hour_of(hh.t, w.off) }, tf("hdrc"), rf(x, c3.top + 50.0, x + cw, c3.top + 66.0), white);
            forecast_icon(hh.code, hh.day, rf(x, c3.top + 70.0, x + cw, c3.top + 100.0));
            text(&graus(hh.temp), tf("cardg"), rf(x, c3.top + 104.0, x + cw, c3.top + 126.0), white);
        }
    }
    let y1 = cards_y + 157.0;
    let c4 = rf(x0, y1, x0 + 2.0 * sm + 16.0, y1 + 143.0);
    glass_card(c4);
    card_head(c4, &tr("UMIDADE"));
    text(&w.hum.map(|v| format!("{}%", v.round() as i32)).unwrap_or_else(|| "—".into()), tf("bigg"), rf(c4.left + 14.0, c4.top + 28.0, c4.right, c4.top + 62.0), white);
    if let Some(humidity) = w.hum {
        let bar = rf(c4.left + 14.0, c4.top + 86.0, c4.right - 14.0, c4.top + 91.0);
        unsafe {
            if let Some(lg) = linear(app2d::rt(), &[(0.0, rgb(255, 210, 120, 1.0)), (0.5, rgb(120, 220, 255, 1.0)), (1.0, rgb(40, 110, 255, 1.0))], pt(bar.left, 0.0), pt(bar.right, 0.0)) {
                app2d::rt().FillRoundedRectangle(&rr(bar, 2.5, 2.5), &lg);
            }
        }
        let px = bar.left + (bar.right - bar.left) * (humidity / 100.0).clamp(0.0, 1.0);
        circle(pt(px, (bar.top + bar.bottom) / 2.0), 4.5, white, true, 1.5);
        let s = if humidity >= 70.0 {
            tr("O ar está úmido agora.")
        } else if humidity <= 35.0 {
            tr("O ar está seco agora.")
        } else {
            tr("Umidade confortável agora.")
        };
        text(&s, tf("smallw"), rf(c4.left + 14.0, c4.top + 100.0, c4.right - 12.0, c4.bottom - 8.0), white);
    }
    let daily_y = oy + daily_top;
    let c5 = rf(wide_x, daily_y, wide_x + wide_w, daily_y + daily_h);
    glass_card(c5);
    {
        let lo = w.days.iter().map(|d| d.lo).fold(999.0f32, f32::min);
        let hi = w.days.iter().map(|d| d.hi).fold(-999.0f32, f32::max);
        for k in 0..rows as usize {
            let d = &w.days[k];
            let yy = c5.top + 8.0 + k as f32 * 42.0;
            if k > 0 {
                fill(rf(c5.left + 14.0, yy, c5.right - 14.0, yy + 0.5), rgb(255, 255, 255, 0.22), 0.0);
            }
            text(&if k == 0 { tr("Hoje") } else { weekday_short(wday_of(d.t + 12.0 * 3600.0, w.off)) }, tf("condtitle"), rf(c5.left + 14.0, yy, c5.left + 64.0, yy + 42.0), white);
            forecast_icon(d.code, true, rf(c5.left + 64.0, yy, c5.left + 100.0, yy + 42.0));
            text(&graus(d.lo), tf("rowr"), rf(c5.left + 96.0, yy, c5.left + 144.0, yy + 42.0), dim);
            let (bx0, bx1, by) = (c5.left + 151.0, c5.right - 64.0, yy + 21.0);
            fill(rf(bx0, by - 2.5, bx1, by + 2.5), rgb(0, 0, 0, 0.16), 2.5);
            let span = (hi - lo).max(1.0);
            let a_ = bx0 + (d.lo - lo) / span * (bx1 - bx0);
            let b_ = bx0 + (d.hi - lo) / span * (bx1 - bx0);
            let e = (a_ + 6.0).max(b_);
            grad_fill(rf(a_, by - 2.5, e, by + 2.5), rgb(255, 196, 64, 1.0), rgb(255, 120, 40, 1.0), pt(a_, 0.0), pt(e, 0.0), 2.5);
            text(&graus(d.hi), tf("rowr"), rf(c5.right - 60.0, yy, c5.right - 12.0, yy + 42.0), white);
        }
    }
    let y2 = y1 + 143.0 + 16.0;
    if let Some(d0) = w.days.first() {
        let c6 = rf(x0, y2, x0 + sm, y2 + 141.0);
        let c7 = rf(x0 + sm + 16.0, y2, x0 + 2.0 * sm + 16.0, y2 + 141.0);
        glass_card(c6);
        card_head(c6, &tr("NASCER DO SOL"));
        text(&hm_of(d0.rise, w.off), tf("bigg"), rf(c6.left + 14.0, c6.top + 28.0, c6.right, c6.top + 62.0), white);
        glass_card(c7);
        card_head(c7, &tr("PÔR DO SOL"));
        text(&hm_of(d0.set, w.off), tf("bigg"), rf(c7.left + 14.0, c7.top + 28.0, c7.right, c7.top + 62.0), white);
        for c in [c6, c7] {
            unsafe {
                if let Ok(g) = d2d().CreatePathGeometry() {
                    if let Ok(s) = g.Open() {
                        let (bx, bw, base) = (c.left + 12.0, c.right - c.left - 24.0, c.top + 112.0);
                        s.BeginFigure(pt(bx, base + 6.0), D2D1_FIGURE_BEGIN_HOLLOW);
                        for k in 1..=30 {
                            let u = k as f32 / 30.0;
                            s.AddLine(pt(bx + bw * u, base + 6.0 - (u as f64 * PI).sin() as f32 * 28.0));
                        }
                        s.EndFigure(D2D1_FIGURE_END_OPEN);
                        let _ = s.Close();
                        br().SetColor(&rgb(255, 255, 255, 0.45));
                        app2d::rt().DrawGeometry(&g, br(), 2.0, None);
                    }
                }
            }
            fill(rf(c.left + 12.0, c.top + 112.0, c.right - 12.0, c.top + 112.6), rgb(255, 255, 255, 0.5), 0.0);
        }
    }
    pop_clip();
}

fn paint() {
    // The frame clock paces Weather. Avoid a second wait for refresh inside EndDraw.
    if !begin_paint_with_options(D2D1_PRESENT_OPTIONS_IMMEDIATELY) {
        return;
    }
    #[cfg(feature = "weather-preview")]
    if preview::active().is_some_and(|p| p.sky_only) {
        let sz = size();
        let app = a();
        app.sky.draw(rf(0., 0., sz.width, sz.height), &app.places[0].wx);
        end_paint();
        return;
    }
    let sz = size();
    let app = a();
    let layout = overlay::Layout::new(bar() > 0.0, app.side);
    let current = app.places.get(app.sel as usize).map(|place| &place.wx);
    let loaded = current.is_some_and(|wx| wx.ok);
    if layout.unified() || loaded {
        let area = rf(layout.left, 0.0, sz.width, sz.height);
        match current {
            Some(wx) => app.sky.draw(area, wx),
            None => app.sky.draw(area, &Wx::default()),
        }
    } else {
        // Classic loading and error states skip the sky pass that normally
        // updates the clock. Stop the previous city's frames immediately.
        app.sky.suspend(wnd());
        clear(if dark() { rgb(30, 30, 30, 1.0) } else { rgb(242, 242, 245, 1.0) });
    }
    let cache = loaded && app.sky.cache_content();
    overlay::paint(layout, cache);
    end_paint();
}

fn paint_content(layout: overlay::Layout, full: bool) {
    a().g_total = 0.;
    if layout.unified() {
        paint_golden(layout, full);
        return;
    }
    a().hits.clear();
    let dark = dark();
    let sz = size();
    let text_c = if dark { rgb(245, 245, 247, 1.0) } else { rgb(29, 29, 31, 1.0) };
    let gray = if dark { rgb(152, 152, 157, 1.0) } else { rgb(134, 134, 139, 1.0) };
    let white = rgb(255, 255, 255, 1.0);
    let dim = rgb(255, 255, 255, 0.7);
    let side = a().side;
    let sb = layout.left;
    let tog = rf(10.0, 10.0, 38.0, 38.0);
    let toggle = |c: Cor| {
        icon_sidebar(pt((tog.left + tog.right) / 2.0, (tog.top + tog.bottom) / 2.0), c);
        hit(3, 0, tog);
    };
    if side {
        fill(rf(0.0, 0.0, sb, sz.height), if dark { rgb(40, 40, 42, 1.0) } else { rgb(236, 236, 240, 1.0) }, 0.0);
        toggle(text_c);
        let add = rf(sb - 40.0, 10.0, sb - 10.0, 38.0);
        text("\u{E710}", tf("icon"), add, text_c);
        hit(2, 0, add);
        let mut y = 48.0;
        if a().achados.is_empty() {
            for i in 0..a().places.len() {
                city_card(i, rf(8.0, y, sb - 8.0, y + 70.0), false, dark, text_c, gray);
                y += 78.0;
            }
        } else {
            lista(y, 8.0, sb - 8.0, text_c, gray);
        }
        if !a().status.is_empty() {
            text(&a().status.clone(), tf("small"), rf(12.0, sz.height - 30.0, sb - 10.0, sz.height - 8.0), gray);
        }
    }
    let sel = a().sel;
    if sel < 0 || sel as usize >= a().places.len() || sz.width - sb < 310.0 {
        if !side {
            toggle(text_c);
        }
        return;
    }
    let pl = a().places[sel as usize].clone();
    let main_r = rf(sb, 0.0, sz.width, sz.height);
    if !pl.wx.ok {
        text(&if pl.pending.is_some() { tr("Carregando…") } else { tr("Sem conexão com o serviço do tempo.") }, tf("cond"), main_r, gray);
        if !side {
            toggle(text_c);
        }
        return;
    }
    let w = &pl.wx;
    if !side {
        if full { hit(3, 0, tog); } else { toggle(white); }
    }
    let ww = sz.width - sb;
    let (pad, y0) = (20.0, 236.0);
    let hr = rf(sb + pad, y0, sz.width - pad, y0 + 124.0);
    let stacked = ww < 660.0;
    let col_w = if stacked { ww - 2.0 * pad } else { (ww - 3.0 * pad) / 2.0 };
    let dr_top = hr.bottom + pad;
    let dr = rf(sb + pad, dr_top, sb + pad + col_w, (sz.height - pad).clamp(dr_top + 354., dr_top + 474.));
    let qx = if stacked { sb + pad } else { dr.right + pad };
    let qy = if stacked { dr.bottom + pad } else { dr.top };
    let qw = (sz.width - pad - qx - pad) / 2.0;
    let qh = 150.0f32.min((dr.bottom - dr.top - pad) / 2.0);
    let scroll = layout_scroll(dr.bottom.max(qy + 2.0 * qh + pad) + pad, sz.height);
    let scroll = if full { 0. } else { scroll };
    let mut transform = mat::ident();
    unsafe {
        rt().GetTransform(&mut transform);
        rt().SetTransform(&mat::mul(&mat::trans(0.0, -scroll), &transform));
    }
    if !full { layout.shade(0.0); }
    text(&if sel == 0 { tr("Meu Local") } else { pl.name.clone() }, tf("city"), rf(sb, 24.0, sz.width, 62.0), white);
    if sel == 0 {
        text(&pl.name, tf("smallc"), rf(sb, 58.0, sz.width, 76.0), dim);
    }
    text(&format!(" {}", graus(w.temp)), tf("temp"), rf(sb, 70.0, sz.width, 170.0), white);
    text(&cond_text(w.code), tf("cond"), rf(sb, 168.0, sz.width, 194.0), white);
    if let Some(d0) = w.days.first() {
        text(&cf!(tr("Máx.: %d°  Mín.: %d°"), tf_(d0.hi).round() as i32, tf_(d0.lo).round() as i32), tf("cond"), rf(sb, 192.0, sz.width, 218.0), white);
    }
    fill(hr, rgb(25, 47, 79, 0.41), 14.0);
    text(&tr("PREVISÃO POR HORA"), tf("small"), rf(hr.left + 14.0, hr.top + 6.0, hr.right, hr.top + 26.0), dim);
    let now = now_unix();
    let start = w.hours.iter().rposition(|h| h.t <= now).unwrap_or(0);
    let n = 24.min(w.hours.len().saturating_sub(start));
    let largura = hr.right - hr.left - 20.0;
    let cw = largura / (n.min((largura / 52.0) as usize).max(1)) as f32;
    let vis = (largura / cw) as usize;
    for k in 0..n.min(vis) {
        let h = &w.hours[start + k];
        let x = hr.left + 10.0 + k as f32 * cw;
        text(&if k == 0 { tr("Agora") } else { hour_of(h.t, w.off) }, tf("card"), rf(x, hr.top + 30.0, x + cw, hr.top + 50.0), white);
        forecast_icon(h.code, h.day, rf(x, hr.top + 52.0, x + cw, hr.top + 84.0));
        text(&graus(h.temp), tf("cardbig"), rf(x, hr.top + 88.0, x + cw, hr.top + 114.0), white);
    }
    fill(dr, rgb(25, 47, 79, 0.41), 14.0);
    text(&tr("PREVISÃO PARA 10 DIAS"), tf("small"), rf(dr.left + 14.0, dr.top + 6.0, dr.right, dr.top + 26.0), dim);
    let lo = w.days.iter().map(|d| d.lo).fold(999.0f32, f32::min);
    let hi = w.days.iter().map(|d| d.hi).fold(-999.0f32, f32::max);
    let row_h = 44.0f32.min((dr.bottom - dr.top - 34.0) / w.days.len().max(1) as f32);
    for (k, d) in w.days.iter().enumerate() {
        let yy = dr.top + 30.0 + k as f32 * row_h;
        if yy + row_h > dr.bottom {
            break;
        }
        text(&if k == 0 { tr("Hoje") } else { weekday_short(wday_of(d.t + 12.0 * 3600.0, w.off)) }, tf("card"), rf(dr.left + 14.0, yy, dr.left + 70.0, yy + row_h), white);
        forecast_icon(d.code, true, rf(dr.left + 64.0, yy, dr.left + 100.0, yy + row_h));
        text(&graus(d.lo), tf("rowr"), rf(dr.left + 96.0, yy, dr.left + 144.0, yy + row_h), dim);
        let (bx0, bx1, by) = (dr.left + 151.0, dr.right - 64.0, yy + row_h / 2.0);
        fill(rf(bx0, by - 2.5, bx1, by + 2.5), rgb(0, 0, 0, 0.18), 2.5);
        let span = (hi - lo).max(1.0);
        let a_ = bx0 + (d.lo - lo) / span * (bx1 - bx0);
        let b_ = bx0 + (d.hi - lo) / span * (bx1 - bx0);
        fill(rf(a_, by - 2.5, (a_ + 6.0).max(b_), by + 2.5), rgb(255, 196, 64, 1.0), 2.5);
        text(&graus(d.hi), tf("rowr"), rf(dr.right - 60.0, yy, dr.right - 12.0, yy + row_h), white);
    }
    let quad = |i: i32, title: &str, big: &str, sub: &str| {
        let x = qx + (i % 2) as f32 * (qw + pad);
        let yy = qy + (i / 2) as f32 * (qh + pad);
        let r = rf(x, yy, x + qw, yy + qh);
        fill(r, rgb(25, 47, 79, 0.41), 14.0);
        text(title, tf("small"), rf(r.left + 14.0, r.top + 6.0, r.right, r.top + 26.0), dim);
        text(big, tf("cityl"), rf(r.left + 14.0, r.top + 30.0, r.right - 8.0, r.top + 70.0), white);
        text(sub, tf("smallwrap"), rf(r.left + 14.0, r.top + 72.0, r.right - 10.0, r.bottom - 8.0), white);
    };
    quad(0, &tr("SENSAÇÃO"), &w.feels.map(graus).unwrap_or_else(|| "—".into()), &sensacao(w));
    quad(1, &tr("UMIDADE"), &w.hum.map(|v| format!("{}%", v.round() as i32)).unwrap_or_else(|| "—".into()), "");
    quad(2, &tr("VENTO"), &w.observation.wind_kmh.map(|v| format!("{} km/h", v.round() as i32)).unwrap_or_else(|| "—".into()), "");
    if let Some(d0) = w.days.first() {
        quad(3, &tr("NASCER DO SOL"), &hm_of(d0.rise, w.off), &format!("{}{}", tr("Pôr do sol: "), hm_of(d0.set, w.off)));
    }
    unsafe { rt().SetTransform(&transform); }
}

/// campo sobre o nome do cartão `i`; só o Enter grava (Esc ou clique fora deixam o nome como estava)
fn renomear(i: usize) {
    if i == 0 || i >= a().places.len() {
        return; // o "Meu Local" tem o rótulo do app
    }
    a().side = true;
    let g = bar() > 0.0;
    // as mesmas posições dos cartões em paint_golden() e paint()
    let (y, x0, x1) = if g { (108.0 + 76.0 * i as f32, 21.0, 202.0) } else { (48.0 + 78.0 * i as f32, 20.0, SB_W - 68.0) };
    field_open(rf(x0, y + 8.0, x1, y + 30.0), &a().places[i].name.clone(), 13.0, true, move |t, key| {
        let nome: String = t.trim().chars().take(60).collect();
        if key == VK_RETURN.0 as i32 && !nome.is_empty() {
            if let Some(p) = a().places.get_mut(i) {
                p.name = nome;
                save();
            }
        }
    });
    invalidate();
}

fn open_search() {
    #[cfg(feature = "weather-preview")]
    if preview::active().is_some() { return; }
    let g = bar() > 0.0;
    let fr = if g { rf(40.0, 71.0, 252.0, 89.0) } else { rf(12.0, 12.0, SB_W - 46.0, 36.0) };
    field_open(fr, "", if g { 14.0 } else { 13.0 }, false, |t, key| {
        if key == VK_RETURN.0 as i32 {
            search(t);
        } else if key == VK_ESCAPE.0 as i32 {
            a().meu_local = false;
        }
    });
}

extern "system" fn proc_(h: HWND, m: u32, w_: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => {
                let start = Instant::now();
                let result = wm_paint(h, paint);
                a().sky.record(start);
                if app2d::s().rt.is_none() { a().overlay = None; }
                return result;
            }
            WM_SHOWWINDOW | WM_WINDOWPOSCHANGED => {
                watch_sky(h);
            }
            WM_POWERBROADCAST => {
                a().sky.power(w_.0, l);
                watch_sky(h);
                invalidate();
                return LRESULT(1);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_GETMINMAXINFO if l.0 != 0 => {
                let min = &mut (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize;
                min.x = (360.0 * sc()) as i32;
                min.y = (300.0 * sc()) as i32;
                return LRESULT(0);
            }
            WM_SIZE => {
                on_size(l);
                a().overlay = None;
                if w_.0 != SIZE_MINIMIZED as usize {
                    let narrow = size().width < 600.0;
                    if narrow != a().compact {
                        a().compact = narrow;
                        a().side = !narrow;
                    }
                }
                watch_sky(h);
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                on_dpi(w_, l);
                return LRESULT(0);
            }
            WM_SETTINGCHANGE => {
                a().sky.settings();
                watch_sky(h);
                invalidate();
                return LRESULT(0);
            }
            WM_DISPLAYCHANGE => {
                a().sky.display_changed(h);
                watch_sky(h);
                invalidate();
            }
            WM_ACTIVATE => {
                a().sky.activate(w_.0 & 0xffff != 0);
                a().sky.settings();
                watch_sky(h);
                invalidate();
            }
            WM_CTLCOLOREDIT => {
                let dc = HDC(w_.0 as *mut _);
                if bar() > 0.0 {
                    if !dark() {
                        return field_colors(dc, colorref(249, 250, 251));
                    }
                    let c = sidebar_color();
                    let mx = |v: f32| ((v + (1.0 - v) * 0.08) * 255.0).round() as u8;
                    return field_colors(dc, colorref(mx(c.r), mx(c.g), mx(c.b)));
                }
                return field_colors(dc, if dark() { colorref(40, 40, 42) } else { colorref(236, 236, 240) });
            }
            WM_FIELDLOST => {
                let fh = app2d::s().field.h;
                if !fh.0.is_null() && GetFocus() != fh {
                    field_close();
                }
                return LRESULT(0);
            }
            WM_DATA => {
                if w_.0 == usize::MAX {
                    let p = *Box::from_raw(l.0 as *mut Place);
                    if !p.name.is_empty() && a().meu_local {
                        a().meu_local = false;
                        a().places.push(p);
                        let last = a().places.len() - 1;
                        a().places.swap(0, last);
                        set_my_place(0);
                        a().select_place(0);
                        save();
                        fetch(0);
                        fetch(last);
                        a().status.clear();
                    } else if !p.name.is_empty() {
                        a().places.push(p);
                        let app = a();
                        app.select_place(app.places.len() as i32 - 1);
                        save();
                        fetch(a().sel as usize);
                        a().status.clear();
                        // adicionado só pelas coordenadas: já oferece o nome (GitHub #81)
                        let n = &a().places[a().sel as usize];
                        if n.name == format!("{}, {}", n.lat, n.lon) {
                            renomear(a().sel as usize);
                        }
                    } else {
                        a().status = tr("Cidade não encontrada.");
                    }
                } else {
                    let wx = *Box::from_raw(l.0 as *mut Wx);
                    accept_forecast(&mut a().places, w_.0, wx);
                    sync_home_cache();
                }
                invalidate();
                return LRESULT(0);
            }
            WM_LISTA => {
                a().achados = *Box::from_raw(l.0 as *mut Vec<(String, Place)>);
                a().achado = 0;
                a().status.clear();
                a().side = true;
                invalidate();
                return LRESULT(0);
            }
            WM_TIMER if w_.0 == TIMER_HOME_CACHE => {
                if sync_home_cache() {
                    invalidate();
                }
                return LRESULT(0);
            }
            WM_TIMER if w_.0 == TIMER_FORECAST => {
                for i in 0..a().places.len() {
                    fetch(i);
                }
                return LRESULT(0);
            }
            clock::FRAME => {
                a().sky.tick(h);
                // Main-loop paints can keep WM_TIMER from being generated on a
                // high refresh display. Promote due timers without removing them
                // or holding app state across a reentrant call to PeekMessage.
                if clock::probe_due(&mut a().last_timer_probe, Instant::now()) {
                    let _ = PeekMessageW(&mut MSG::default(), h, WM_TIMER, WM_TIMER, PM_NOREMOVE);
                }
                return LRESULT(0);
            }
            WM_TIMER if w_.0 == TIMER_SKY => {
                a().sky.tick(h);
                return LRESULT(0);
            }
            WM_TIMER if w_.0 == sky::WATCH => {
                watch_sky(h);
                if a().sky.preferences_changed() { invalidate(); }
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                overlay::scroll(wheel_delta(w_) / 120.0 * 60.0);
                return LRESULT(0);
            }
            WM_LBUTTONDOWN | WM_RBUTTONUP => {
                if !app2d::s().field.h.0.is_null() {
                    field_close();
                }
                let s_ = sc();
                let (x, y) = (get_x_lparam(l) as f32 / s_, get_y_lparam(l) as f32 / s_);
                // linha da lista escolhe; qualquer outro clique fecha a lista
                let linha = a().hits.iter().find(|ht| ht.kind == 4 && in_rect(&ht.r, x, y)).map(|ht| ht.arg);
                if let Some(i) = linha {
                    if m == WM_LBUTTONDOWN {
                        escolher(i as usize);
                    }
                    return LRESULT(0);
                }
                fechar_lista();
                for ht in a().hits.clone() {
                    if !in_rect(&ht.r, x, y) {
                        continue;
                    }
                    match ht.kind {
                        3 => {
                            a().side = !a().side;
                            invalidate();
                        }
                        2 => {
                            if !a().side {
                                a().side = true;
                                a().overlay = None;
                                paint();
                            }
                            open_search();
                            invalidate();
                        }
                        1 => {
                            if m == WM_RBUTTONUP {
                                let scr = to_screen(h, get_x_lparam(l), get_y_lparam(l));
                                if let Ok(mm) = CreatePopupMenu() {
                                    if ht.arg > 0 {
                                        append_menu(mm, MF_STRING, 2, &tr("Usar como Meu Local"));
                                        append_menu(mm, MF_STRING, 3, &tr("Renomear"));
                                    }
                                    append_menu(mm, MF_STRING | if a().places.len() > 1 { MF_ENABLED } else { MF_GRAYED }, 1, &tr("Apagar"));
                                    let k = TrackPopupMenu(mm, TPM_RETURNCMD | TPM_RIGHTBUTTON, scr.x, scr.y, 0, h, None).0;
                                    let _ = DestroyMenu(mm);
                                    if k == 3 {
                                        a().select_place(ht.arg);
                                        renomear(ht.arg as usize);
                                    } else if k == 2 {
                                        a().places.swap(0, ht.arg as usize);
                                        set_my_place(0);
                                        a().select_place(0);
                                        save();
                                    } else if k == 1 && a().places.len() > 1 {
                                        a().places.remove(ht.arg as usize);
                                        if ht.arg == 0 {
                                            set_my_place(0);
                                        }
                                        a().select_place(0);
                                        save();
                                    }
                                }
                            } else if a().sel != ht.arg {
                                a().select_place(ht.arg);
                            }
                            invalidate();
                        }
                        _ => {}
                    }
                    return LRESULT(0);
                }
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                let ctrl = key_down(VK_CONTROL.0);
                if ctrl && w_.0 == 'W' as usize {
                    let _ = DestroyWindow(h);
                }
                if ctrl && w_.0 == 'R' as usize {
                    for i in 0..a().places.len() {
                        fetch(i);
                    }
                }
                if !a().achados.is_empty() {
                    // o teclado na lista de escolha
                    match VIRTUAL_KEY(w_.0 as u16) {
                        VK_UP => a().achado = a().achado.saturating_sub(1),
                        VK_DOWN => a().achado = (a().achado + 1).min(a().achados.len() - 1),
                        VK_RETURN => escolher(a().achado),
                        VK_ESCAPE => fechar_lista(),
                        _ => {}
                    }
                    invalidate();
                    return LRESULT(0);
                }
                if w_.0 == VK_UP.0 as usize && a().sel > 0 {
                    let app = a();
                    app.select_place(app.sel - 1);
                    invalidate();
                }
                if w_.0 == VK_DOWN.0 as usize && ((a().sel + 1) as usize) < a().places.len() {
                    let app = a();
                    app.select_place(app.sel + 1);
                    invalidate();
                }
                return LRESULT(0);
            }
            WM_DESTROY => {
                a().overlay = None;
                a().sky.shutdown(h);
                let _ = KillTimer(h, TIMER_FORECAST);
                let _ = KillTimer(h, TIMER_HOME_CACHE);
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(h, m, w_, l)
    }
}

fn main() {
    if !app2d::init() {
        std::process::exit(1);
    }
    *A.get() = Some(App {
        side: true,
        file: data_path("clima.txt"),
        meu_local: tem_arg("--meu-local"),
        ..Default::default()
    });
    #[cfg(feature = "weather-preview")]
    if let Some(p) = preview::active() {
        preview::load(p);
    } else {
        load();
    }
    #[cfg(not(feature = "weather-preview"))]
    load();
    let disp = if has_font("SF Pro Display") { "SF Pro Display".to_string() } else { family() };
    let ic = icon_family();
    use DWRITE_TEXT_ALIGNMENT_CENTER as C;
    use DWRITE_TEXT_ALIGNMENT_LEADING as L;
    use DWRITE_TEXT_ALIGNMENT_TRAILING as T;
    let f = |s: f32, w_: DWRITE_FONT_WEIGHT, al: DWRITE_TEXT_ALIGNMENT, wrap: bool, fam: Option<&str>| fmt_full(s, w_, al, wrap, fam);
    let me = DWRITE_FONT_WEIGHT_MEDIUM;
    let sb_ = DWRITE_FONT_WEIGHT_SEMI_BOLD;
    let small_w = f(11.5, me, L, true, None);
    let small_wrap = f(12.0, me, L, true, None);
    unsafe {
        let _ = small_w.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
    }
    let t = &mut a().tf;
    for (k, v) in [
        ("city", f(30.0, me, C, false, Some(&disp))),
        ("cityl", f(30.0, me, L, false, Some(&disp))),
        ("temp", f(92.0, DWRITE_FONT_WEIGHT_THIN, C, false, Some(&disp))),
        ("cond", f(18.0, me, C, false, None)),
        ("small", f(12.0, me, L, false, None)),
        ("smallwrap", small_wrap),
        ("smallc", f(13.0, me, C, false, None)),
        ("card", f(14.0, me, C, false, None)),
        ("cardbig", f(18.0, me, C, false, None)),
        ("rowr", f(16.0, me, T, false, None)),
        ("side", f(15.0, sb_, L, false, None)),
        ("sidetemp", f(30.0, DWRITE_FONT_WEIGHT_LIGHT, T, false, Some(&disp))),
        ("icon", f(16.0, DWRITE_FONT_WEIGHT_NORMAL, C, false, Some(&ic))),
        ("cityg", f(22.0, me, C, false, Some(&disp))),
        ("tempg", f(64.0, DWRITE_FONT_WEIGHT_THIN, C, false, Some(&disp))),
        ("condg", f(14.0, sb_, C, false, None)),
        ("hdr", f(11.0, sb_, L, false, None)),
        ("hdrc", f(12.0, sb_, C, false, None)),
        ("bigg", f(26.0, me, L, false, Some(&disp))),
        ("smallw", small_w),
        ("searchg", f(14.0, DWRITE_FONT_WEIGHT_NORMAL, L, false, None)),
        ("condtitle", f(14.0, sb_, L, false, None)),
        ("cardg", f(14.0, sb_, C, false, None)),
    ] {
        t.insert(k, v);
    }
    set_bar_wanted(52.0);
    set_bar_sempre(); // o Clima do macOS 15 também tem a barra unificada, com a busca na lateral
    let aq = !semaforo::leopard();
    let size = if aq { (1070, 768) } else { (1080, 760) };
    let (class, live) = ("ClimaJanela", true);
    #[cfg(feature = "weather-preview")]
    let (class, live, size) = match preview::active() {
        Some(p) => ("WacOSWeatherPreview", false, p.viewport.unwrap_or(size)),
        None => (class, live, size),
    };
    let Some(h) = create_main(class, &tr("Clima"), proc_, size.0, size.1) else { std::process::exit(1) };
    a().sky.attach(h);
    ao_trocar_tema(invalidate);
    if app2d::size().width < 600.0 {
        a().compact = true;
        a().side = false;
    }
    if live {
        for i in 0..a().places.len() {
            fetch(i);
        }
        sync_home_cache();
        unsafe {
            SetTimer(h, TIMER_FORECAST, 15 * 60 * 1000, None);
            SetTimer(h, TIMER_HOME_CACHE, 2000, None);
        }
        if modo_foto() {
            foto_aguardar(|| a().places.iter().any(|p| p.pending.is_some()));
        }
    }
    #[cfg(feature = "weather-preview")]
    preview::measure_photo();
    show(h, if live { SW_SHOWNORMAL } else { SW_SHOWNOACTIVATE });
    watch_sky(h);
    if a().meu_local {
        a().side = true;
        paint();
        open_search();
        a().status = tr("Digite a cidade do Meu Local");
        invalidate();
    }
    std::process::exit(run());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn city_changes_clear_the_previous_scroll_extent() {
        let mut app = App::default();
        for index in [1, 0, 0] {
            app.g_scroll = 160.;
            app.g_total = 1120.;
            app.select_place(index);
            assert_eq!(app.sel, index);
            assert_eq!((app.g_scroll, app.g_total), (0., 0.));
        }
    }

    #[test]
    fn scrolling_respects_the_new_layout_on_resize() {
        assert_eq!(scroll_offset(840., 901., 731.), 170.);
        assert_eq!(scroll_offset(840., 901., 920.), 0.);
        assert_eq!(scroll_offset(840., 1374., 360.), 840.);
        assert_eq!(scroll_offset(-60., 901., 360.), 0.);
    }

    #[test]
    fn replies_follow_the_place_after_reorder_or_removal() {
        let mut places = vec![
            Place { pending: Some(10), ..Default::default() },
            Place { pending: Some(11), ..Default::default() },
        ];
        places.swap(0, 1);
        accept_forecast(&mut places, 10, Wx { ok: true, temp: 16.0, ..Default::default() });
        assert_eq!(places[1].wx.temp, 16.0);
        places.remove(0);
        accept_forecast(&mut places, 11, Wx { ok: true, temp: -8.0, ..Default::default() });
        assert_eq!(places[0].wx.temp, 16.0);
        places[0].pending = Some(12);
        accept_forecast(&mut places, 12, Wx::default());
        assert_eq!(places[0].wx.temp, 16.0);
        assert!(places[0].pending.is_none());
    }

    #[test]
    fn parses_plain_and_fullwidth_coordinates() {
        assert_eq!(
            parse_manual_coords("39.885, 117.754"),
            Some(("39.8850, 117.7540".into(), "39.8850".into(), "117.7540".into()))
        );
        assert_eq!(
            parse_manual_coords("39.885，117.754"),
            Some(("39.8850, 117.7540".into(), "39.8850".into(), "117.7540".into()))
        );
        assert_eq!(
            parse_manual_coords("-22.9056 -47.0608"),
            Some(("-22.9056, -47.0608".into(), "-22.9056".into(), "-47.0608".into()))
        );
    }

    #[test]
    fn parses_named_coordinates() {
        assert_eq!(
            parse_manual_coords("玉田县 39.885, 117.754"),
            Some(("玉田县".into(), "39.8850".into(), "117.7540".into()))
        );
        assert_eq!(
            parse_manual_coords("Yutian: 39.885, 117.754"),
            Some(("Yutian".into(), "39.8850".into(), "117.7540".into()))
        );
        assert_eq!(
            parse_manual_coords("鸦鸿桥镇：39.7521，117.6432"),
            Some(("鸦鸿桥镇".into(), "39.7521".into(), "117.6432".into()))
        );
    }

    #[test]
    fn rejects_out_of_range_or_plain_city_names() {
        assert_eq!(parse_manual_coords("91.0, 10.0"), None);
        assert_eq!(parse_manual_coords("10.0, 181.0"), None);
        assert_eq!(parse_manual_coords("NaN, 10.0"), None);
        assert_eq!(parse_manual_coords("Tangshan"), None);
        assert_eq!(parse_manual_coords("Paris 15 20"), None);
        assert_eq!(parse_manual_coords("10001"), None);
    }
}
