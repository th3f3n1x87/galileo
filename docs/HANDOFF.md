# Handoff

Documento da aggiornare **a fine di ogni sessione**: cosa c'è, cosa manca, cosa fare dopo.

## Stato al 2026-10-30 — v0.1.0

- Repo privato: `th3f3n1x87/galileo` (branch `main`, tag `v0.1.0`).
- Nome definitivo del progetto: **Galileo** (in precedenza Geora, poi Gaia: non riusare quei nomi).
- Cartella di lavoro: `E:\dev\Galileo`. Fino alla rinomina manuale è ancora `E:\dev\Geora`, perché durante la sessione era bloccata: chiudere Claude Code ed eseguire `Rename-Item E:\dev\Geora Galileo`. Il remote git non cambia.
- Release v0.1.0: https://github.com/th3f3n1x87/galileo/releases/tag/v0.1.0 (zip Windows x64 + sha256, build locale, nessuna CI usata).
- Piattaforma: Windows 11, Rust 1.99, wgpu 30 (via eframe 0.37), egui 0.37.

### Verificato in questa sessione
- `cargo test --workspace` verde (geodesia, tile, camera, KML/KMZ round-trip, stili, decodifica terreno, geocoding).
- Test di rete (`--ignored`): download dei tile Esri e Terrarium e ricerca Nominatim funzionano.
- `cargo clippy --workspace --all-targets` senza warning.
- Verifiche visive con `GALILEO_AUTOSHOT`: globo intero, Roma a 1,5 km con tilt, Cervino in 3D con terreno, sample.kml (albero, percorso, poligono con foro, MultiGeometry, traccia). Circa 60 FPS (vsync) in debug.

### Non verificato o noto
- Le interazioni manuali (drag dei vertici, drag & drop nell'albero, dialoghi file, screenshot da menu) sono implementate ma non provate a mano: **da provare per prime**.
- Rendering dei GroundOverlay verificato solo nel codice: il campione non include l'immagine `files/overlay.png`.
- Le icone remote (per esempio i pushpin di Google) si caricano via HTTP. Finché non arrivano, al loro posto c'è un pin disegnato.
- La ricostruzione degli overlay KML quando arriva nuovo terreno rifà tutto il layer (throttling 1 s): con file molto grandi (>100k vertici) può rallentare.
- Linee "clampToGround" con terreno molto ripido possono intersecare il suolo: non c'è vero draping, solo densificazione e bias di profondità.
- Le calotte polari (>85.05°) sono colori piatti.
- Linux e macOS non sono mai stati compilati.

## Sessione 2026-10-31 (non rilasciata, su `main`, ultimo commit funzionale `dfd0c6a`)

In sintesi, dopo v0.1.0 sono stati aggiunti: segnaposto trascinabili, selettore di icone, poligoni al suolo con stencil volume e opacità, zoom fluido con fade-in delle tile, profilo altimetrico, cerchio nel righello, esplorazione a terra con l'omino e LOD a priorità. Tutto è nel CHANGELOG alla voce `[Unreleased]`: alla prossima release diventerà la v0.2.0 (oppure v0.1.1, a scelta dell'utente).

Dettaglio delle richieste dell'utente:
Richieste dell'utente dopo la prova dei segnaposto:
1. Spostare i segnaposto con il mouse dopo aver abilitato la modifica, come per percorsi e poligoni. Fatto: checkbox in Proprietà, voce "✏ Modifica sul globo" nel menu dell'albero e nel balloon. Si trascina l'intera icona (`edit_handles`/`handle_at` in `app.rs`).
2. Cambiare l'icona dei segnaposto. Fatto: `app/galileo/src/icons.rs` contiene la palette delle icone standard Google `mapfiles/kml` (scaricate via HTTP, in cache), le icone da file e da URL, l'hotSpot e `pack_local_icons` per l'export KMZ.

Verificato: test, clippy e un autoshot con 10 icone della palette (ancoraggio corretto). **Da provare a mano con l'utente**: il trascinamento e il selettore nella finestra Proprietà.

Seconda tornata di richieste (stessa sessione):
3. Poligoni "bucherellati" in montagna e trasparenza: risolto con gli stencil shadow volume (vedi ARCHITECTURE) e con i cursori di opacità. Verificato con autoshot sul Cervino: area con foro e due aree sovrapposte semitrasparenti.
4. Profilo altimetrico dei percorsi (`app/galileo/src/profile.rs`). Verificato con un test di rete (`matterhorn_profile`, ignorato di default) e con un autoshot (`GALILEO_PROFILE=1`). Nota: con AWS Terrain il picco del Cervino risulta circa 4280 m invece di 4478 m, per i limiti del DEM.
5. Cerchio nel righello. Compila ma **non è stato provato a mano**.
6. Zoom a scatti: zoom con easing (`nav.rs`, `zoom_pending`) e fade-in delle tile (`globe.rs`, `FADE_SECS`). **Da far giudicare all'utente.**

7. Esplorazione a terra con l'omino (`app/galileo/src/walk.rs`, `Navigator::walk`). La camera in prima persona è un `OrbitCamera` con range 1 m e tilt oltre i 90°: nel resto del codice non cambia nulla. Il LOD ora è a priorità (`Globe::select`). Verificato con autoshot (`GALILEO_WALK`) davanti al Cervino. **Da provare a mano**: il trascinamento dell'omino, la discesa, WASD, l'uscita. Nota per l'utente: a terra le immagini vicine restano sfocate perché Esri arriva al massimo a z19 (circa 0,3 m/px). Per le foto a livello strada servirebbero le API di Mapillary con un token gratuito (Street View non è utilizzabile per i termini d'uso).

"Ed altro" (richiesta generica dell'utente su ciò che manca rispetto a Google Earth), da proporre nella prossima sessione: percorso e poligono 3D nel righello, tour, slider temporale, import GPX/CSV, edifici 3D.

## Regole concordate con l'utente
- **GitHub Actions solo manuali** (`workflow_dispatch`): i test si fanno in locale. La CI parte solo quando l'utente dice "facciamo test con rilascio" (`gh workflow run ci.yml`).
- Release locali: `pwsh scripts/release.ps1 -Version X.Y.Z` (test, build, zip, tag, `gh release create`).
- UI in italiano, codice e commenti in inglese, Conventional Commits.

## Prossimi passi consigliati (in ordine)
1. Raccogliere il riscontro dell'utente sulle funzioni nuove, non provate a mano: omino (trascinamento, discesa, WASD, uscita), trascinamento dei segnaposto, selettore di icone, cerchio, profilo (hover e selezione), fluidità dello zoom. Poi la release (`scripts/release.ps1`), quando l'utente la chiede.
2. Proposte in sospeso per l'utente: foto a livello strada con Mapillary (serve un token gratuito), percorso e poligono 3D nel righello, tour, slider temporale, import GPX/CSV.
3. Prova manuale guidata: disegno, salvataggio KMZ e riapertura, drag & drop nell'albero, screenshot da menu.
4. Icona nell'eseguibile (`winresource` + `assets/galileo.ico`) e associazione dei file .kml/.kmz.
5. Slider temporale (TimeSpan/TimeStamp) e NetworkLink con refresh (vedi ROADMAP).
6. Generazione delle mesh terreno su thread worker e ricostruzione incrementale degli overlay.
7. Build Linux e macOS (`gh workflow run ci.yml -f all_platforms=true`, solo su richiesta).

## Comandi utili
```powershell
cargo run --release -p galileo                       # avvio
cargo run -p galileo -- samples\sample.kml            # con un file
$env:GALILEO_VIEW="45.97,7.66,9000,70,200"; $env:GALILEO_AUTOSHOT="shot.png;20"; cargo run -p galileo
$env:GALILEO_WALK="45.9935,7.715,240,8"; $env:GALILEO_AUTOSHOT="walk.png;25"; cargo run -p galileo   # a terra
$env:GALILEO_PROFILE="1"; cargo run -p galileo -- percorso.kml   # profilo della prima linea
cargo test -p galileo -- --ignored        # profilo reale sul Cervino (rete)
cargo test --workspace; cargo clippy --workspace --all-targets -- -D warnings
cargo test -p galileo-tiles -p galileo-services -- --ignored   # rete
```

## Mappa del codice
- Camera e precisione: `crates/galileo-core/src/camera.rs`
- LOD, residenza tile, terreno: `crates/galileo-render/src/globe.rs`
- Pipeline GPU e shader: `crates/galileo-render/src/gpu.rs`, `crates/galileo-render/src/shaders/`
- KML → geometria: `app/galileo/src/overlays.rs`
- Stato dell'app e viewport: `app/galileo/src/app.rs`; UI: `app/galileo/src/ui.rs`; navigazione: `app/galileo/src/nav.rs`
- Esplorazione a terra (omino): `app/galileo/src/walk.rs`
- Profilo altimetrico: `app/galileo/src/profile.rs`
- Icone dei segnaposto (palette, hotSpot, impacchettamento KMZ): `app/galileo/src/icons.rs`
- Righello e strumenti di disegno (cerchio compreso): `app/galileo/src/tools.rs`
- Volumi stencil dei poligoni al suolo: `OverlayBuilder::add_ground_volume` in `crates/galileo-render/src/mesh.rs`, pipeline in `gpu.rs` (`volume_pipeline`)
