//! Loaded KML layers ("My Places" + temporary places) and feature addressing.

use std::path::PathBuf;

use galileo_kml::{
    Common, Container, ContainerKind, Feature, Kml, KmlFile, StyleIndex, StyleSelector,
};

pub const MY_PLACES: u64 = 1;

pub struct Layer {
    pub id: u64,
    pub file: KmlFile,
    /// File the layer was opened from / saved to.
    pub path: Option<PathBuf>,
    /// Temporary places are not persisted automatically.
    pub temporary: bool,
    /// Geometry must be rebuilt for rendering.
    pub render_dirty: bool,
    /// Unsaved changes.
    pub modified: bool,
    pub styles: StyleIndex,
}

impl Layer {
    pub fn root(&self) -> &Feature {
        &self.file.kml.root
    }

    pub fn name(&self) -> &str {
        self.file.kml.root.name()
    }

    pub fn touch(&mut self) {
        self.render_dirty = true;
        self.modified = true;
        self.styles = StyleIndex::build(&self.file.kml.root);
    }
}

/// Address of a feature: layer id + child-index path from the layer root.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FeatureRef {
    pub layer: u64,
    pub path: Vec<usize>,
}

impl FeatureRef {
    pub fn root(layer: u64) -> Self {
        Self {
            layer,
            path: Vec::new(),
        }
    }

    pub fn child(&self, i: usize) -> Self {
        let mut p = self.path.clone();
        p.push(i);
        Self {
            layer: self.layer,
            path: p,
        }
    }

    pub fn parent(&self) -> Option<Self> {
        let mut p = self.path.clone();
        p.pop()?;
        Some(Self {
            layer: self.layer,
            path: p,
        })
    }

    pub fn is_ancestor_of(&self, o: &FeatureRef) -> bool {
        self.layer == o.layer && o.path.len() > self.path.len() && o.path.starts_with(&self.path)
    }
}

pub struct Places {
    pub layers: Vec<Layer>,
    next_id: u64,
}

impl Places {
    pub fn new(my_places: KmlFile) -> Self {
        let mut p = Self {
            layers: Vec::new(),
            next_id: MY_PLACES + 1,
        };
        p.layers.push(Layer {
            id: MY_PLACES,
            styles: StyleIndex::build(&my_places.kml.root),
            file: my_places,
            path: None,
            temporary: false,
            render_dirty: true,
            modified: false,
        });
        p
    }

    pub fn empty_my_places() -> KmlFile {
        KmlFile::new(Kml::new("I miei luoghi"))
    }

    pub fn add_layer(&mut self, file: KmlFile, path: Option<PathBuf>) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.layers.push(Layer {
            id,
            styles: StyleIndex::build(&file.kml.root),
            file,
            path,
            temporary: true,
            render_dirty: true,
            modified: false,
        });
        id
    }

    pub fn layer(&self, id: u64) -> Option<&Layer> {
        self.layers.iter().find(|l| l.id == id)
    }

    pub fn layer_mut(&mut self, id: u64) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|l| l.id == id)
    }

    pub fn my_places(&self) -> &Layer {
        &self.layers[0]
    }

    pub fn get(&self, r: &FeatureRef) -> Option<&Feature> {
        self.layer(r.layer)?.file.kml.root.at_path(&r.path)
    }

    /// Mutable access; marks the layer as modified and dirty.
    pub fn get_mut(&mut self, r: &FeatureRef) -> Option<&mut Feature> {
        let l = self.layer_mut(r.layer)?;
        l.render_dirty = true;
        l.modified = true;
        l.file.kml.root.at_path_mut(&r.path)
    }

    /// Rebuild the style index after edits of a layer.
    pub fn refresh_styles(&mut self, layer: u64) {
        if let Some(l) = self.layer_mut(layer) {
            l.styles = StyleIndex::build(&l.file.kml.root);
        }
    }

    pub fn remove(&mut self, r: &FeatureRef) -> Option<Feature> {
        let (last, parent) = r.path.split_last()?;
        let l = self.layer_mut(r.layer)?;
        let Feature::Container(c) = l.file.kml.root.at_path_mut(parent)? else {
            return None;
        };
        if *last >= c.children.len() {
            return None;
        }
        let f = c.children.remove(*last);
        l.touch();
        Some(f)
    }

    /// Insert into a container (or next to a non-container target). Returns the new address.
    pub fn insert(
        &mut self,
        target: &FeatureRef,
        f: Feature,
        index: Option<usize>,
    ) -> Option<FeatureRef> {
        let is_container = matches!(self.get(target)?, Feature::Container(_));
        let (parent, idx) = if is_container {
            (target.clone(), index)
        } else {
            let p = target.parent()?;
            (p, Some(target.path.last().copied().unwrap_or(0) + 1))
        };
        let l = self.layer_mut(parent.layer)?;
        let Feature::Container(c) = l.file.kml.root.at_path_mut(&parent.path)? else {
            return None;
        };
        let i = idx.unwrap_or(c.children.len()).min(c.children.len());
        c.children.insert(i, f);
        l.touch();
        Some(parent.child(i))
    }

    /// Move a feature into another container; returns the new address.
    pub fn move_to(&mut self, from: &FeatureRef, to: &FeatureRef) -> Option<FeatureRef> {
        if from == to || from.path.is_empty() || from.is_ancestor_of(to) {
            return None;
        }
        // Copy styles referenced from another layer so the feature keeps its look.
        let styles: Vec<StyleSelector> = if from.layer != to.layer {
            self.layer(from.layer)
                .map(|l| l.styles.all().cloned().collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let resources = if from.layer != to.layer {
            self.layer(from.layer)
                .map(|l| l.file.resources.clone())
                .unwrap_or_default()
        } else {
            Default::default()
        };
        // Removing `from` shifts later siblings: fix up the destination path.
        let mut to = to.clone();
        if from.layer == to.layer && from.path.len() <= to.path.len() {
            let n = from.path.len();
            if to.path[..n - 1] == from.path[..n - 1] && to.path[n - 1] > from.path[n - 1] {
                to.path[n - 1] -= 1;
            }
        }
        let f = self.remove(from)?;
        let new = self.insert(&to, f, None)?;
        if !styles.is_empty()
            && let Some(l) = self.layer_mut(to.layer)
        {
            let common = l.file.kml.root.common_mut();
            for s in styles {
                if !common.styles.iter().any(|e| e.id() == s.id()) {
                    common.styles.push(s);
                }
            }
            for (k, v) in resources {
                l.file.resources.entry(k).or_insert(v);
            }
            l.touch();
        }
        Some(new)
    }

    pub fn swap_with_sibling(&mut self, r: &FeatureRef, delta: isize) -> Option<FeatureRef> {
        let (last, parent) = r.path.split_last()?;
        let l = self.layer_mut(r.layer)?;
        let Feature::Container(c) = l.file.kml.root.at_path_mut(parent)? else {
            return None;
        };
        let j = *last as isize + delta;
        if j < 0 || j as usize >= c.children.len() {
            return None;
        }
        c.children.swap(*last, j as usize);
        l.touch();
        let mut p = r.path.clone();
        *p.last_mut().unwrap() = j as usize;
        Some(FeatureRef {
            layer: r.layer,
            path: p,
        })
    }

    /// Standalone KmlFile for exporting a feature (with shared styles and referenced resources).
    pub fn export_file(&self, r: &FeatureRef) -> Option<KmlFile> {
        let l = self.layer(r.layer)?;
        let f = l.file.kml.root.at_path(&r.path)?.clone();
        let mut kml = if r.path.is_empty() {
            l.file.kml.clone()
        } else {
            let mut k = Kml::from_feature(f);
            let common = k.root.common_mut();
            for s in l.styles.all() {
                if !common.styles.iter().any(|e| e.id() == s.id()) {
                    common.styles.push(s.clone());
                }
            }
            k
        };
        if kml.root.name().is_empty() {
            kml.root.common_mut().name = l.name().to_string();
        }
        let mut file = KmlFile::new(kml);
        file.resources = l.file.resources.clone();
        Some(file)
    }
}

pub fn new_folder(name: &str) -> Feature {
    Feature::Container(Container {
        kind: ContainerKind::Folder,
        common: Common::named(name),
        children: Vec::new(),
    })
}
