# Galileo

![Galileo – Monte Rosa in 3D](docs/screenshot.png)

Globo virtuale desktop ad alte prestazioni scritto in Rust, con funzionalità ispirate a Google Earth:
globo 3D con immagini satellitari e terreno, import/export **KML/KMZ**, luoghi, ricerca, misure e disegno.

Piattaforma principale: **Windows** (DirectX 12 / Vulkan). Linux e macOS sono previsti: il codice è già multipiattaforma (wgpu + egui), ma build e test sono pianificati nella [roadmap](docs/ROADMAP.md).

## Funzionalità (v0.1)

- **Globo 3D**: LOD quadtree in base all'errore in pixel, culling su frustum e orizzonte, precisione relativa all'occhio in `f64` (niente jitter a livello strada), reversed-Z, MSAA 4x, atmosfera.
- **Terreno 3D** da tile RGB (AWS Terrarium di default, MapTiler/Mapbox con chiave), con esagerazione regolabile.
- **Sorgenti configurabili**: Esri World Imagery, OpenStreetMap, Esri Street/Topo, sovrapposizioni (confini e luoghi, strade), oppure URL XYZ/TMS/WMTS/quadkey personalizzati con chiave API.
- **Cache su disco** dei tile con dimensione massima e pulizia LRU; caricamento multi-thread con priorità e cancellazione.
- **KML/KMZ**: import (menu, drag & drop, riga di comando) ed export di qualsiasi luogo o cartella; round-trip senza perdite degli elementi non supportati (vedi [supporto KML](docs/KML_SUPPORT.md)).
- **Luoghi**: "I miei luoghi" persistenti e luoghi temporanei, albero con visibilità, trascinamento, cartelle, menu contestuali, sposta su/giù.
- **Disegno**: segnaposto, percorsi e poligoni; editor proprietà (nome, descrizione, coordinate, modalità altitudine, stile, vista). Segnaposto spostabili e vertici modificabili trascinandoli sul globo ("✏ Modifica sul globo"); icone scelte da una palette standard, da file o da URL.
- **Righello**: linea, percorso, poligono e cerchio con lunghezza, direzione, raggio, perimetro e area geodetici (WGS84).
- **Profilo altimetrico** di percorsi e tracce: grafico interattivo con quote, dislivelli e pendenze, punto corrispondente sul globo e selezione di un tratto.
- **Ricerca**: luoghi e indirizzi (Nominatim/OSM) o coordinate (decimali, GMS).
- **Esplorazione a terra**: trascina l'omino sul globo per camminare sul terreno in prima persona (WASD, mouse per guardarsi intorno, Q/E per la quota, Esc per uscire).
- **Altro**: griglia lat/lon adattiva, bussola, salva immagine, coordinate e quota sotto il cursore, unità metriche/imperiali, statistiche (F3).

## Requisiti

- Windows 10/11 x64 con GPU compatibile DirectX 12 o Vulkan.
- Connessione internet per immagini, terreno e ricerca (i tile già visti restano in cache).

## Build

```powershell
rustup update stable          # Rust 1.88+ (edition 2024)
cargo run --release -p galileo
cargo run --release -p galileo -- percorso\file.kmz   # apre un file all'avvio
```

Test e controlli (sempre in locale):

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
cargo test -p galileo-tiles -p galileo-services -- --ignored   # test di rete
```

## Navigazione

| Azione | Comando |
|---|---|
| Spostare il globo | trascina con il tasto sinistro |
| Zoom (verso il cursore, fluido) | rotella, oppure trascina con il tasto destro |
| Ruotare / inclinare | trascina con il tasto centrale, oppure Shift + sinistro |
| Zoom avanti / indietro | doppio clic sinistro / destro |
| Spostare / ruotare da tastiera | frecce / Shift + frecce |
| Nord in alto · vista dall'alto · globo intero | `N` · `U` · `R` |
| Apri · salva I miei luoghi | `Ctrl+O` · `Ctrl+S` |
| Segnaposto · percorso · poligono · righello | `Ctrl+Shift+P` · `T` · `G` · `R` |
| Termina disegno · annulla ultimo punto · annulla | `Invio` / doppio clic · `Backspace` · `Esc` |
| Salva immagine · statistiche | `Ctrl+Alt+S` · `F3` |
| Esplorazione a terra | trascina l'omino sul globo; poi `W A S D`/frecce, trascina per guardare, `Shift` corri, `Q`/`E` quota, doppio clic vai lì, `Esc` esci |

## Dati e file

| Cosa | Dove (Windows) |
|---|---|
| Impostazioni | `%APPDATA%\Galileo\config\settings.toml` |
| I miei luoghi | `%APPDATA%\Galileo\data\myplaces.kml` |
| Cache tile | `%LOCALAPPDATA%\Galileo\cache\tiles` |

## Attribuzioni

- Immagini: © Esri, Maxar, Earthstar Geographics e GIS User Community; © OpenStreetMap contributors.
- Terreno: Mapzen / AWS Terrain Tiles (SRTM, GMTED, ETOPO1 e altri).
- Ricerca: Nominatim © OpenStreetMap contributors (max 1 richiesta/s).

Le tile di Google Earth non vengono usate: i loro termini non ne consentono l'uso in applicazioni di terze parti. L'uso dei servizi gratuiti è soggetto ai rispettivi termini; per un uso intenso conviene configurare un provider con chiave API.

## Documentazione

- [Architettura](docs/ARCHITECTURE.md)
- [Supporto KML/KMZ](docs/KML_SUPPORT.md)
- [Roadmap](docs/ROADMAP.md)
- [Handoff per la prossima sessione](docs/HANDOFF.md)
- [Changelog](CHANGELOG.md)

## Licenza

Copyright © 2026 th3f3n1x87.

Galileo è software libero: puoi ridistribuirlo e/o modificarlo secondo i termini della GNU General Public License, versione 3 o (a tua scelta) qualsiasi versione successiva, come pubblicata dalla Free Software Foundation. È distribuito senza alcuna garanzia. Vedi [LICENSE](LICENSE).

Le immagini e i dati altimetrici restano dei rispettivi proprietari e sono soggetti ai loro termini d'uso (vedi sopra).
