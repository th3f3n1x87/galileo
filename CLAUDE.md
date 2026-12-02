# Galileo — note per Claude

Leggi prima `docs/HANDOFF.md` (stato, regole, prossimi passi) e `docs/ARCHITECTURE.md`.

## Regole
- Il nome del progetto è **Galileo** (non Geora/Gaia, non "Galileo Earth"). Repo: `th3f3n1x87/galileo` (pubblico, GPL-3.0-or-later).
- Test e build **solo in locale**. Non aggiungere trigger automatici ai workflow GitHub Actions (solo `workflow_dispatch`) e non lanciarli se l'utente non lo chiede esplicitamente ("facciamo test con rilascio").
- Release: `pwsh scripts/release.ps1 -Version X.Y.Z`, poi aggiorna CHANGELOG e HANDOFF.
- UI in italiano; codice, commenti e messaggi di commit in inglese (Conventional Commits).
- Aggiorna `docs/HANDOFF.md` a fine sessione.

## Comandi
- `cargo test --workspace` · `cargo clippy --workspace --all-targets -- -D warnings` · `cargo fmt --all`
- `cargo run --release -p galileo [file.kmz]`
- Verifica visiva senza interazione: `GALILEO_VIEW="lat,lon,range,tilt,heading"` + `GALILEO_AUTOSHOT="out.png;secondi"`; `GALILEO_PROFILE=1` apre il profilo altimetrico della prima linea del file passato; `GALILEO_WALK="lat,lon[,heading,pitch]"` parte in esplorazione a terra; `GALILEO_HOME` cambia la cartella dati (default `galileo-data/`, ignorata da git).

## API delle dipendenze (versioni recenti, diverse dagli esempi comuni)
- egui 0.37: `App::ui(&mut self, ui, frame)`, `egui::Panel::left/top/bottom(..).show(ui, ..)`, `MenuBar::new().ui`, `ui.close()`, `Id::unique`.
- wgpu 30: `bind_group_layouts: &[Option<&BindGroupLayout>]`, `immediate_size`, `depth_write_enabled: Option<bool>`, `depth_compare: Option<_>`, vertex `buffers: &[Option<VertexBufferLayout>]`, `multiview_mask`.
- quick-xml 0.42: eventi `GeneralRef` separati dal testo; `normalized_value(XmlVersion)`.
- glam 0.34: le proiezioni sono scritte a mano in `camera.rs`.
