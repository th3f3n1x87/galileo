# Architettura

## Crate

```
crates/galileo-core      geodesia WGS84, tile Web Mercator, camera orbitale, formattazione (no GPU)
crates/galileo-kml       modello KML 2.2, parser (quick-xml → DOM → modello), writer, KMZ, stili
crates/galileo-tiles     sorgenti tile, loader con priorità, cache su disco, decodifica immagini/terreno
crates/galileo-services  geocoding Nominatim (rate limit 1 req/s, cache in memoria)
crates/galileo-render    Globe (CPU: LOD, residenza, mesh) + GlobeRenderer (GPU: wgpu)
app/galileo              app eframe: UI, navigazione, luoghi, strumenti, impostazioni
```

Dipendenze: `core` ← `tiles` ← `render` ← `app`; `kml` e `services` sono indipendenti.

## Flusso per frame

1. **Input** (`app/nav.rs`): drag "grab" (rotazione rigida del globo che mantiene il punto afferrato sotto il cursore), zoom verso il cursore con easing esponenziale (`zoom_pending`, ancora fissa sotto il cursore), tilt/heading, tastiera, fly-to (`OrbitCamera::interpolate`). In esplorazione a terra (`app/walk.rs`) l'input va a `Walk`, che produce un `OrbitCamera` equivalente: target 1 m davanti all'occhio e tilt = 90° + pitch, così picking, culling e overlay non cambiano.
2. **ViewState** (`core/camera.rs`): matrici in `f64`. La view contiene solo la rotazione (occhio nell'origine) e la proiezione è prospettica reversed-Z con far infinito.
3. **Globe::update** (`render/globe.rs`):
   - consuma i risultati del loader (immagini → `Ready`, heightmap → `terrain_epoch++`);
   - promuove fino a `uploads_per_frame` immagini decodificate a upload GPU;
   - **selezione LOD**: parte dai 4 tile z1 e raffina mentre la dimensione proiettata di un texel supera `lod_threshold` px. Una coda a priorità raffina prima il tile con l'errore maggiore: se si esaurisce `max_draws`, per esempio a terra guardando l'orizzonte, restano nitidi i tile vicini. Il culling usa una sfera calcolata su 3×3 punti campione, alle quote min/max della heightmap più fine che copre il tile;
   - per ogni tile scelto costruisce o riusa la mesh 33×33 con skirt (terreno campionato da un tile antenato di 3 livelli), richiede l'immagine propria e usa l'antenato residente più fine con un sotto-rettangolo UV come fallback;
   - evizione LRU di texture, mesh e heightmap;
   - `TileLoader::end_frame()` scarta le richieste in coda non rinnovate nel frame.
4. **Overlay KML** (`app/overlays.rs`): ricostruiti quando un layer è "dirty" o, con throttling di 1 s, quando arriva nuovo terreno. Le geometrie sono raggruppate in chunk per tile z5, ciascuno con la propria origine.
5. **SceneCallback** (`render/gpu.rs`): in `prepare` applica upload ed evizioni, scrive un uniform dinamico per ogni draw e renderizza offscreen (MSAA + depth) nell'ordine cielo → tile → sovrapposizioni → calotte → ground overlay → poligoni → poligoni al suolo (stencil) → linee. Le tile appena caricate vengono disegnate sopra l'antenato con alpha crescente (fade-in di 350 ms). In `paint` copia il risultato nel pass di egui.
6. **2D**: icone (ancorate con l'hotSpot di `app/icons.rs`), etichette (con declutter), maniglie di modifica, bussola, omino e marcatore del profilo, disegnati con il painter di egui.

## Profilo altimetrico

`app/profile.rs` ricampiona il percorso in 800 punti equidistanti (geodetici) e su un thread scarica le tile DEM della sorgente di terreno (AWS Terrarium se il terreno è disattivato). Lo zoom è scelto in base alla spaziatura, più un livello, e abbassato finché le tile non sono più di 96. I dati non dipendono dalla vista né dall'esagerazione. Il dislivello usa un'isteresi di 1 m e le pendenze una media mobile. Il grafico è disegnato con il painter di egui.

## Precisione

Le posizioni dei vertici sono `f32` relative a un'origine (centro del tile o del chunk). L'MVP per draw è `proj * view_rot * translate(origin - eye)`, calcolato in `f64` e poi convertito in `f32`, quindi gli errori restano sotto il millimetro vicino alla camera. I poligoni non al suolo sono spinti verso la camera con un bias moltiplicativo su `z` (reversed-Z) per evitare z-fighting con il terreno.

### Poligoni al suolo (clampToGround)

Sono prismi chiusi (`OverlayBuilder::add_ground_volume`: calotte sopra e sotto il terreno campionato, ±3 km più la freccia della corda, e pareti sui lati di bordo della triangolazione), disegnati con la tecnica z-fail degli stencil shadow volume:

1. pass stencil senza colore: le facce posteriori dietro il terreno incrementano, quelle anteriori decrementano;
2. pass colore sulle facce posteriori dove lo stencil è diverso da zero, che poi viene azzerato.

Il colore cade esattamente sul terreno visibile a qualsiasi LOD, funziona con l'occhio dentro il volume e ogni pixel è fuso una volta per gruppo. Il depth buffer è `Depth32FloatStencil8` (feature richiesta all'avvio in `main.rs`), con fallback `Depth24PlusStencil8`.

## Tile e cache

- Chiave: `TileKey { source: content_hash(id, url, key, kind, encoding), tile }`. Cambiare URL o chiave invalida automaticamente la cache.
- Cache: `cache/tiles/<hash>/<z>/<x>/<y>` (byte grezzi); i tile mancanti (404) sono salvati come file vuoti. Le risorse URL (icone) vanno in `cache/tiles/res/<hash>`.
- Decodifica: RGBA8 con catena di mip (box filter) per le immagini; heightmap `f32` per Terrarium o Mapbox RGB.

## Robustezza GPU

Se la GPU non trova una texture o una mesh referenziata (per esempio un frame scartato da egui), lo segnala in `MissingReport`. Al frame successivo il `Globe` dimentica quelle voci e le ricarica.

## KML

`xml.rs` costruisce un DOM minimale, `read.rs` lo converte nel modello tipizzato e `write.rs` fa il percorso inverso. Gli elementi sconosciuti finiscono in `Common.extra`, `Style.extra`, `Geometry::Raw` o `Feature::Raw` e vengono riscritti identici. I test di round-trip sono in `crates/galileo-kml/tests/roundtrip.rs`.

## Diagnostica

- `F3` mostra FPS, tile, texture, mesh, coda di download e MB scaricati.
- `GALILEO_VIEW="lat,lon,range[,tilt,heading]"` imposta la vista iniziale.
- `GALILEO_AUTOSHOT="out.png;secondi"` salva uno screenshot dopo N secondi, stampa le statistiche ed esce. Serve per verifiche visive automatiche.
- `RUST_LOG=galileo=debug,galileo_tiles=debug` aumenta il dettaglio dei log.
