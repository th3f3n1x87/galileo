<div align="center">

# 🌍 Galileo

**Globo virtuale 3D open source per desktop, scritto in Rust.**
Immagini satellitari, terreno in rilievo, KML/KMZ, misure, profili altimetrici ed esplorazione a terra.

[![Release](https://img.shields.io/github/v/release/th3f3n1x87/galileo?label=release)](https://github.com/th3f3n1x87/galileo/releases/latest)
[![License: GPL v3](https://img.shields.io/badge/licenza-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg?logo=rust)](https://www.rust-lang.org)
[![Platform](https://img.shields.io/badge/piattaforma-Windows%20%C2%B7%20Linux%20%C2%B7%20macOS-lightgrey.svg)](#requisiti)

![Galileo – Monte Rosa in 3D](docs/screenshot.png)

[Download](#download) · [Funzionalità](#funzionalità) · [Comandi](#comandi) · [Compilare](#compilare-dai-sorgenti) · [Roadmap](docs/ROADMAP.md) · [Changelog](CHANGELOG.md)

</div>

---

Galileo è un'alternativa libera e leggera ai globi virtuali come Google Earth: un unico eseguibile nativo, senza account né telemetria, che usa sorgenti di mappe aperte o configurabili e legge e scrive i tuoi file **KML/KMZ** senza perdere dati.

## Download

Scarica l'ultima versione dalla pagina [**Releases**](https://github.com/th3f3n1x87/galileo/releases/latest), estrai lo zip e avvia `galileo.exe`. Non serve installazione.

Per aprire un file all'avvio: `galileo.exe percorso\file.kmz`, oppure trascinalo nella finestra.

## Funzionalità

### 🌐 Globo e terreno
- Globo 3D con livello di dettaglio adattivo, precisione `f64` relativa all'occhio (niente tremolii a livello strada), reversed-Z, MSAA 4x e atmosfera.
- **Terreno 3D** da tile altimetriche (AWS Terrain di default, MapTiler/Mapbox con chiave), con esagerazione regolabile.
- **Sorgenti di mappe configurabili**: Esri World Imagery, OpenStreetMap, Esri Street/Topo, livelli di confini, luoghi e strade, oppure URL XYZ/TMS/WMTS/quadkey personalizzati con chiave API.
- Zoom fluido verso il cursore e comparsa in dissolvenza delle immagini nuove.
- Cache su disco con limite di dimensione e caricamento multi-thread con priorità.

### 📍 Luoghi e KML/KMZ
- Import da menu, drag & drop o riga di comando; export di qualsiasi luogo o cartella in KML o KMZ.
- Round-trip senza perdite: gli elementi non supportati vengono conservati (vedi [supporto KML](docs/KML_SUPPORT.md)).
- "I miei luoghi" persistenti e luoghi temporanei, con albero, cartelle, visibilità e trascinamento.
- Segnaposto, linee, poligoni con fori, estrusioni, MultiGeometry, `gx:Track` e GroundOverlay.

### ✏️ Disegno e misure
- Segnaposto, percorsi e poligoni, con editor delle proprietà (stile, opacità, altitudine, vista).
- Segnaposto e vertici modificabili trascinandoli sul globo; oltre 90 icone standard, oppure icone da file o URL.
- Poligoni al suolo che seguono esattamente il rilievo, anche in alta montagna.
- **Righello** geodetico (WGS84): linea, percorso, poligono e cerchio, con lunghezza, direzione, perimetro e area.
- **Profilo altimetrico** di percorsi e tracce: quote, dislivelli, pendenze, punto corrispondente sul globo e statistiche di un tratto selezionato.

### 🚶 Esplorazione
- **A terra in prima persona**: trascina l'omino sul globo e cammina sul terreno con WASD.
- **Ricerca** di luoghi e indirizzi (Nominatim/OSM) o di coordinate (decimali, GMS).
- Griglia lat/lon, bussola, coordinate e quota sotto il cursore, unità metriche o imperiali, salvataggio dell'immagine.

## Comandi

| Azione | Comando |
|---|---|
| Spostare il globo | trascina con il tasto sinistro |
| Zoom verso il cursore | rotella, oppure trascina con il tasto destro |
| Ruotare / inclinare | trascina con il tasto centrale, oppure Shift + sinistro |
| Zoom avanti / indietro | doppio clic sinistro / destro |
| Spostare / ruotare da tastiera | frecce / Shift + frecce |
| Nord in alto · vista dall'alto · globo intero | `N` · `U` · `R` |
| Apri · salva I miei luoghi | `Ctrl+O` · `Ctrl+S` |
| Segnaposto · percorso · poligono · righello | `Ctrl+Shift+P` · `T` · `G` · `R` |
| Termina disegno · annulla ultimo punto · annulla | `Invio` / doppio clic · `Backspace` · `Esc` |
| Salva immagine · statistiche | `Ctrl+Alt+S` · `F3` |
| Esplorazione a terra | trascina l'omino sul globo; poi `W A S D`/frecce, trascina per guardare, `Shift` corri, `Q`/`E` quota, doppio clic per andare in un punto, `Esc` esci |

## Requisiti

- **Windows 10/11 x64** con GPU DirectX 12 o Vulkan: piattaforma principale, con build pronte nelle release.
- **Linux** (Vulkan, X11/Wayland) e **macOS** (Metal): il codice è multipiattaforma (wgpu + egui) e si compila dai sorgenti; i pacchetti sono in [roadmap](docs/ROADMAP.md).
- Connessione internet per immagini, terreno e ricerca. Le aree già visitate restano in cache.

## Compilare dai sorgenti

Serve [Rust](https://rustup.rs) 1.88 o successivo (edition 2024).

```sh
git clone https://github.com/th3f3n1x87/galileo.git
cd galileo
cargo run --release -p galileo
```

Su Linux servono anche le librerie di sistema per finestre e dialoghi:

```sh
sudo apt install libxkbcommon-dev libgtk-3-dev libwayland-dev
```

Test e controlli:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
cargo test -p galileo-tiles -p galileo-services -- --ignored   # test che usano la rete
```

### Struttura

| Crate | Contenuto |
|---|---|
| `crates/galileo-core` | Geodesia WGS84, coordinate, tile, camera |
| `crates/galileo-kml` | Parser e writer KML 2.2 / KMZ con round-trip |
| `crates/galileo-tiles` | Sorgenti di mappe, loader multi-thread, cache su disco |
| `crates/galileo-render` | Rendering wgpu del globo, del terreno e degli overlay |
| `crates/galileo-services` | Ricerca e geocoding |
| `app/galileo` | Applicazione desktop (egui) |

Dettagli in [architettura](docs/ARCHITECTURE.md).

## Dati e file

Galileo è **portabile**: tutti i dati restano in una cartella `galileo-data` accanto a `galileo.exe`. Non scrive nel profilo utente né nel registro. Per spostare o fare il backup di tutto basta copiare la cartella del programma.

| Cosa | Percorso |
|---|---|
| Impostazioni (comprese le chiavi API) | `galileo-data\config\settings.toml` |
| Stato della finestra | `galileo-data\config\app.ron` |
| I miei luoghi | `galileo-data\data\myplaces.kml` |
| Icone importate | `galileo-data\data\icons\` |
| Cache delle mappe | `galileo-data\cache\tiles\` |

- Avviato dai sorgenti con `cargo run`, Galileo usa `galileo-data` nella radice del repository. La cartella è esclusa da git, come i file di credenziali (`.env`, chiavi, `secrets*.toml`): non finisce mai su GitHub.
- La variabile d'ambiente `GALILEO_HOME` sceglie un'altra cartella.
- Se la cartella del programma non è scrivibile (per esempio in `C:\Program Files`), Galileo ripiega su `%APPDATA%\Galileo` e `%LOCALAPPDATA%\Galileo`.
- Al primo avvio importa impostazioni, luoghi e icone dalle cartelle di sistema usate dalla v0.1.x. I file originali restano dove sono.

## Contribuire

Segnalazioni e proposte sono benvenute nelle [Issues](https://github.com/th3f3n1x87/galileo/issues). Per le pull request: codice e commenti in inglese, messaggi di commit in stile [Conventional Commits](https://www.conventionalcommits.org), `cargo fmt`, `clippy` e test verdi in locale. Le vulnerabilità di sicurezza vanno segnalate in privato (vedi [SECURITY.md](SECURITY.md)).

## Attribuzioni

- Immagini: © Esri, Maxar, Earthstar Geographics e GIS User Community; © OpenStreetMap contributors.
- Terreno: Mapzen / AWS Terrain Tiles (SRTM, GMTED, ETOPO1 e altri).
- Ricerca: Nominatim © OpenStreetMap contributors (massimo 1 richiesta al secondo).

Galileo non usa le immagini di Google Earth: i loro termini non ne consentono l'uso in applicazioni di terze parti. I servizi gratuiti sono soggetti ai rispettivi termini d'uso; per un uso intenso conviene configurare un provider con chiave API.

## Licenza

Copyright © 2026 th3f3n1x87.

Galileo è software libero: puoi ridistribuirlo e/o modificarlo secondo i termini della [GNU General Public License](LICENSE), versione 3 o (a tua scelta) qualsiasi versione successiva, come pubblicata dalla Free Software Foundation. È distribuito senza alcuna garanzia.

Le immagini e i dati altimetrici restano dei rispettivi proprietari e sono soggetti ai loro termini d'uso.
