# Weather scenes

Weather and the desktop Weather widget share [one native renderer](../../comum/src/weather_sky.rs).
The app owns its list of cities, search and refresh cycle. Shell owns the desktop
widgets, the saved forecast and the existing menu bar, Island and Siri readings.
The two processes do not share graphics resources.

## Preview on Windows

Use PowerShell 7 from `rust-teste` with the usual WacOS Rust build prerequisites.
The first render compiles the requested preview binaries. The script builds into
`target/weather-preview` and uses a separate fixture profile under its output
directory. It never starts a desktop Shell. The fixture requires no API access.
Normal builds omit the `weather-preview` feature.

```powershell
$env:CARGO_BUILD_JOBS = '1'
./ferramentas/weather-preview.ps1 -List
./ferramentas/weather-preview.ps1 -Condition partly-cloudy -Time sunset -Surface all
./ferramentas/weather-preview.ps1 -Condition wmo-97 -Time night -At 3.315 -SkyOnly
./ferramentas/weather-preview.ps1 -Condition heavy-rain -From clear -FromTime sunrise -Wind 42 -Direction 250 -Live
./ferramentas/weather-preview.ps1 -Condition snow -Time night -Surface large -WidgetStyle dark -Quality low
./ferramentas/weather-preview.ps1 -Condition all -Time day -Surface all -OutputDir ./target/weather-day
```

The default output is `$env:TEMP/WacOS-weather`. Use a different `-OutputDir`
for each comparison. A repeated condition, time and surface replace that PNG.
The clock and forecast are fixed at a fictional equatorial location. A named
fixture controls art direction and uses the nearest existing forecast symbol.
Use `wmo-<number>` for the exact provider mapping and localized condition label.
The foreground shows the destination reading during a transition, as it does
when new data arrives. Only the app animates. Widget photos ignore elapsed
animation time and show the destination, unless you pin an explicit blend.

| Controls | Meaning |
| --- | --- |
| `-Condition`, `-Surface` | A name, an array of names, a WMO code or `all`. Surfaces are `app`, `small`, `medium`, `large` and `all`. |
| `-Time`, `-FromTime` | `dawn`, `sunrise`, `day`, `noon`, `sunset`, `twilight`, `night` |
| `-At`, `-From`, `-Progress` | Elapsed seconds, optional origin condition and optional fixed blend from 0 to 1. Omit progress to play the actual transition. |
| `-Clouds`, `-Visibility`, `-Temperature` | Percent, meters and degrees Celsius |
| `-Wind`, `-Direction`, `-Intensity` | km/h, degrees the wind comes from, normalized precipitation strength from 0 to 1 for a wet or snowy profile |
| `-Quality`, `-ReducedMotion` | `high`, `balanced` or `low`. Reduced motion freezes the scene, removes lightning and skips automatic transitions. |
| `-Viewport`, `-Scroll`, `-SkyOnly` | App window in DIPs from `360x300` to `2560x1440`, scroll offset in DIPs and optional sky without controls. Pixel dimensions depend on DPI and window borders. |
| `-Style`, `-Light` | `leopard`, `sequoia`, `tahoe`, `golden` and optional light UI |
| `-WidgetStyle`, `-Scale` | `standard`, `dark`, `glass` or `tinted` and a raster scale from 0.5 to 4. Glass styles require a compatible Shell theme. The PNG models a translucent backdrop without a live desktop. |
| `-Live` | One app window. System motion and power restrictions still apply. Widgets use the Shell photo entry point. |
| `-Measure` | Collect up to 3,600 draws after ten warm-ups. Photo mode measures offscreen drawing. Live mode tests the foreground cadence without activating the window. It writes paint times and intervals separately and closes automatically. Keep it visible and use photo mode for static profiles. |

## Live observations

The shared [forecast parser](../../comum/src/weather_sky/forecast.rs) requests
[Open-Meteo](https://open-meteo.com/en/docs) data in the existing metric units,
with Unix times, automatic time zone selection and the original forecast horizons
of ten days in Weather and three in Shell. Only the UI converts temperatures.
Interval totals become hourly rates using the reported interval in seconds.
Rain and showers contribute millimeters, snow contributes centimeters.
A missing interval leaves the rate unset. Malformed optional samples are
skipped individually. An invalid current temperature or missing first day's
range rejects the response so tomorrow's values cannot appear as today's.
A failed refresh keeps the previous usable reading for the same location.

[Report::from_code](../../comum/src/weather_sky/condition.rs) is the shared
source for scene selection, symbols and compact condition groups. All other
values, including missing codes and reserved integers, select a quiet neutral
sky. No severe-weather classification is inferred from wind or color.

| WMO values | Scene behavior |
| --- | --- |
| 0, 1, 2, 3 | Clear, mostly clear, broken cloud and overcast starting densities |
| 45, 48 | Drifting fog, plus a frost edge for rime |
| 51, 53, 55 | Three densities of short, fine drizzle |
| 56, 57 | Light or dense freezing drizzle |
| 61, 63, 65 | Rain through heavy rain, with distant curtains |
| 66, 67 | Freezing rain of two strengths |
| 71, 73, 75, 77 | Flurries, snow, heavy snow and small grains |
| 80, 81, 82 | Three rain shower strengths with room for breaks in cover |
| 85, 86 | Lighter or heavier snow showers |
| 95, 97 | Thunderstorms and stronger storms |
| 96, 99 | Thunderstorms with two levels of hail |

The [fixture catalog](../../comum/src/weather_sky/preview.rs) contains 34
weather families plus unknown. Real cover, visibility, temperature, precipitation
and wind can produce sunlit showers, windblown snow or simultaneous rain and
snow without changing a report's meaning. Smoke, dust, named tropical cyclones
and other unsupported diagnoses are available for art review only. Defaults in
[Scene::resolve](../../comum/src/weather_sky/scene.rs) set visual weights,
such as 48% broken cloud, a 12 km/h drift and a 254° wind source when those
inputs are absent. They never fill missing measurements in the UI.

## Rendering and lifecycle

- [Light](../../comum/src/weather_sky/light.rs) uses UTC, the forecast coordinates,
  local rise and set times and the phase series shared with the Moon widget.
  The projected bodies are approximate. Their positions are composed around
  the readings. Without coordinates the sky uses available solar times, the
  day flag or a local 06–18 hour arc, and omits the Moon.
- A monotonic timeline integrates velocity and blends new reports over 2.8 s.
  An interrupted blend starts at the visible frame. Solar changes are sampled
  every 30 s and blended over 28 s. Suspended time does not accumulate into
  a catch-up burst.
- Direct2D draws atmospheric gradients, stellar and lunar light, moving cloud
  layers, shafts, mist, precipitation, ice and scrims. The [asset notes](../../comum/assets/sky/CREDITS.md)
  cover the original procedural masks and existing CC0 detail. WIC decodes
  textures lazily. A failed optional layer leaves the base gradient in place.
- Falling snow in the app reuses a 12 KiB bitmap with three soft particle
  shapes. A DPI-aware filter keeps small flakes visible between physical
  pixels. All positions, speeds and opacity changes are still computed at
  draw time. The vector path handles still widgets and bitmap failures.
- The Weather window draws the sky behind its unified and classic layouts.
  A transparent foreground keeps text and controls out of the animation loop.
  It starts at viewport size and expands to the forecast height on the first
  scroll. The sidebar and toolbar stay fixed while the forecast moves in
  whole device pixels. A wheel event at the scroll limit does no work.
  An active clock at 59.94 Hz or faster combines wheel events into the
  next scheduled paint. Slower and static scenes request an immediate
  repaint. Switching cities resets the offset. Other input, data, time, settings,
  size, DPI and target changes invalidate the cache. A layer above 8.4 million
  pixels (about 32 MiB) or a failed capture falls back to a viewport-sized
  layer when possible, then direct drawing.
- [WidgetSky](../../shell/src/widgets/sky.rs) renders still snapshots in
  standard and dark styles. Transparent and tinted styles keep the Shell's
  native backdrop and accent when available. With reduced transparency or
  no supported backdrop, the widget falls back to a solid sky. The small
  layout leaves room for a left-aligned temperature. The medium reserves a
  six-hour strip and the large reserves three rows. The desktop has no sky
  timer, animation worker or per-frame text cache. Forecast and settings
  changes refresh the snapshot. The existing minute tick updates daylight
  and forecast hours, deferring covered widgets until they reappear.
- In the foreground, [cadence](src/clock.rs) follows the window's display
  refresh rate at high quality on AC power. A monotonic worker posts at most
  one pending frame message. Weather requests [immediate Direct2D presentation](https://learn.microsoft.com/en-us/windows/win32/api/d2d1/ne-d2d1-d2d1_present_options)
  on its window target to avoid a second wait for refresh in the UI thread.
  Other apps retain the original target options. When the [DWM timing sample](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ns-dwmapi-dwm_timing_info)
  matches the requested period, the worker schedules the draw one third
  into the refresh interval. This leaves two thirds for drawing and desktop
  composition. The phase is checked once per second, on startup, after a
  missed deadline, on resume or when the cadence changes. The worker keeps
  its regular deadlines for missing, stale or mismatched samples.
  During animation the UI checks for due window
  timers at most ten times per second. A filtered `PeekMessageW` lets the
  message loop service visibility, settings and forecast timers even when
  frame messages would otherwise keep them waiting. Sustained overruns lower
  the refresh target toward 60 Hz. Recovery requires 180 samples with headroom. In
  the background or WacOS light mode, high quality requests up to 60 Hz for
  active weather or 30 Hz for calm skies. On battery, balanced quality
  requests up to 30 or 20 Hz. A second budget reduces particles and layers
  under sustained load and requires 120 fast draws to recover a quality
  level. Reduced motion, disabled Windows animations, Energy Saver and
  remote sessions select a still sky.
- The app parks its frame worker when hidden, minimized, offscreen or covered
  by an opaque window. The once-per-second visibility check is conservative
  about translucent overlays and does not combine multiple rectangles.
  Partial coverage keeps motion eligible. After 20 seconds of continuous
  occlusion, the app releases its sky and foreground caches. Resource loss,
  target replacement and teardown discard stale graphics resources.

## Validation

```powershell
cargo test --locked -p wacos-comum -p wacos-clima -p wacos-shell --features weather-preview -- --test-threads=1
./ferramentas/weather-preview.ps1 -Condition heavy-rain -Live -Measure 240
./ferramentas/weather-preview.ps1 -Condition heavy-snow -Surface large -Scale 1.75 -Measure 120
./build-rust.ps1 -Unica
```

Native tests use a WIC target to compare repeated frames, real motion, reduced
motion, clipping, fixed controls at fractional DPI, lightning locality, target
replacement and failure fallback.
Compare on the same system. Fonts, DPI, GPU and composition vary across PCs.
Paint intervals measure message-loop pacing. A display presentation trace is
required to count frames actually displayed.
