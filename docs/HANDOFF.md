# Handoff

Documento da aggiornare **a fine di ogni sessione**: cosa c'è, cosa manca, cosa fare dopo.

## Sessione 2026-12-02

- Rimosso ogni riferimento alla vecchia organizzazione, anche dalla storia git (riscritta con `git filter-repo`, force-push di `main` e dei tag `v0.1.0`/`v0.1.1`). L'autore è `th3f3n1x87`. Anche le email di commit e tag sono state riscritte con l'indirizzo noreply `15888700+th3f3n1x87@users.noreply.github.com`, che ora è anche lo `user.email` globale di git. Backup della storia già pulita: `E:\dev\Galileo-backup-2026-12-02-clean.bundle`. Cancellata l'esecuzione della CI legata ai vecchi commit.
- Cartelle dati: `%APPDATA%\Galileo` (config, data) e `%LOCALAPPDATA%\Galileo` (cache). È la stessa cartella dove eframe salva `data\app.ron`. I dati dell'utente sono stati spostati a mano: non c'è codice di migrazione.
- Gli zip delle release v0.1.0 e v0.1.1 sono stati ricompilati dai tag riscritti e ricaricati.
- La finestra Informazioni mostra la licenza GPL e il link al repo (non rilasciato).
- Avviso non bloccante di cargo: la dipendenza `lru` di `galileo-render` risulta inutilizzata.
- **Dati portabili** (`Paths::detect` in `app/galileo/src/settings.rs`): tutto va in `galileo-data/` accanto all'exe. Con `cargo run` è nella radice del workspace (`E:\dev\Galileo\galileo-data`), riconosciuta risalendo da `target/`. Override con `GALILEO_HOME`. Se la cartella non è scrivibile si usano le cartelle di sistema. Al primo avvio vengono importati settings, myplaces e icone della v0.1.x (copiati, non spostati, cache esclusa). `galileo-data/` e i file di credenziali sono in `.gitignore`. Verificato con un autoshot: luoghi e ultima vista caricati dalla nuova cartella.

## Stato al 2026-11-30 — v0.1.1, repo pubblico

- Repo **pubblico** `th3f3n1x87/galileo`, licenza **GPL-3.0-or-later** (prima era proprietaria). Cartella: `E:\dev\Galileo` (rinomina già fatta).
- Release v0.1.1: https://github.com/th3f3n1x87/galileo/releases/tag/v0.1.1 (zip Windows x64 + sha256, build locale). Contiene tutto il lavoro post-0.1.0 descritto sotto.
- CI manuale su tutte le piattaforme (run 46478378457): **verde su Windows, Ubuntu e macOS**. È la prima volta che Linux e macOS compilano e passano i test.
- README riscritto per il pubblico, aggiunto `SECURITY.md`. About del repo: descrizione in italiano e topic.
- User-Agent HTTP con l'URL del repo (richiesto dalla policy di Nominatim).
- Restrizioni del repo:
  - ruleset `protect-main` (niente force-push né cancellazione di main) e `protect-release-tags` (tag `v*` non modificabili né cancellabili); gli admin possono fare bypass;
  - Actions limitate a quelle di GitHub più `dtolnay/rust-toolchain` e `Swatinem/rust-cache`; `GITHUB_TOKEN` in sola lettura di default; approvazione richiesta per i workflow dei contributori esterni;
  - secret scanning con push protection, avvisi e fix automatici di Dependabot, segnalazione privata delle vulnerabilità;
  - wiki, projects e discussions disattivati; merge solo squash, con cancellazione del branch dopo il merge.
- Nota: con il repo pubblico i minuti di Actions sui runner standard sono gratuiti, ma la regola resta: CI solo manuale e su richiesta.

## Stato al 2026-10-30 — v0.1.0

- Nome definitivo del progetto: **Galileo** (in precedenza Geora, poi Gaia: non riusare quei nomi).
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

## Sessione 2026-10-31 (rilasciata in v0.1.1)

In sintesi, dopo v0.1.0 sono stati aggiunti: segnaposto trascinabili, selettore di icone, poligoni al suolo con stencil volume e opacità, zoom fluido con fade-in delle tile, profilo altimetrico, cerchio nel righello, esplorazione a terra con l'omino e LOD a priorità. Tutto è nel CHANGELOG alla voce `[0.1.1]`.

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
1. Raccogliere il riscontro dell'utente sulle funzioni nuove, non provate a mano: omino (trascinamento, discesa, WASD, uscita), trascinamento dei segnaposto, selettore di icone, cerchio, profilo (hover e selezione), fluidità dello zoom. 
2. Proposte in sospeso per l'utente: foto a livello strada con Mapillary (serve un token gratuito), percorso e poligono 3D nel righello, tour, slider temporale, import GPX/CSV.
3. Prova manuale guidata: disegno, salvataggio KMZ e riapertura, drag & drop nell'albero, screenshot da menu.
4. Icona nell'eseguibile (`winresource` + `assets/galileo.ico`) e associazione dei file .kml/.kmz.
5. Slider temporale (TimeSpan/TimeStamp) e NetworkLink con refresh (vedi ROADMAP).
6. Generazione delle mesh terreno su thread worker e ricostruzione incrementale degli overlay.
7. Pacchetti Linux e macOS nelle release: la CI compila già, va esteso `release.yml` (solo su richiesta).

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
