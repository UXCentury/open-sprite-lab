//! Layer groups (folders). A layer joins a group through `Layer::group`; the group itself
//! (name, visibility, lock, opacity, folded state) lives in `Sprite::groups`. A group's layers
//! always sit next to each other in the layer order: [`tidy`] restores that after any edit.

use crate::model::{LayerGroup, Project, Sprite};
use crate::ops::R;
use serde_json::Value;

/// Keep groups consistent: drop links to missing groups, drop empty groups, and gather each
/// group's layers next to its topmost one (keeping their order).
pub fn tidy(s: &mut Sprite) {
    let known: Vec<String> = s.groups.iter().map(|g| g.id.clone()).collect();
    for l in &mut s.layers {
        if l.group.as_ref().is_some_and(|g| !known.contains(g)) {
            l.group = None;
        }
    }
    s.groups.retain(|g| s.layers.iter().any(|l| l.group.as_deref() == Some(&g.id)));
    // rebuild top-down: the first time a group shows up, all its layers come in at that spot
    let mut top_down: Vec<_> = std::mem::take(&mut s.layers).into_iter().rev().collect();
    let mut out = Vec::with_capacity(top_down.len());
    while !top_down.is_empty() {
        let l = top_down.remove(0);
        if let Some(g) = l.group.clone() {
            out.push(l);
            let mut i = 0;
            while i < top_down.len() {
                if top_down[i].group.as_deref() == Some(&g) {
                    out.push(top_down.remove(i));
                } else {
                    i += 1;
                }
            }
        } else {
            out.push(l);
        }
    }
    out.reverse();
    s.layers = out;
}

fn block(s: &Sprite, i: usize) -> (usize, usize) {
    let Some(g) = s.layers[i].group.clone() else { return (i, i) };
    let (mut a, mut b) = (i, i);
    while a > 0 && s.layers[a - 1].group.as_ref() == Some(&g) {
        a -= 1;
    }
    while b + 1 < s.layers.len() && s.layers[b + 1].group.as_ref() == Some(&g) {
        b += 1;
    }
    (a, b)
}

impl Project {
    fn sprite_of_layer(&self, layer: &str) -> R<(usize, usize)> {
        self.sprites.iter().enumerate().find_map(|(si, s)| s.layers.iter().position(|l| l.id == layer).map(|li| (si, li))).ok_or_else(|| format!("no layer '{layer}'"))
    }

    fn sprite_of_group(&self, group: &str) -> R<usize> {
        self.sprites.iter().position(|s| s.groups.iter().any(|g| g.id == group)).ok_or_else(|| format!("no layer group '{group}'"))
    }

    pub fn group(&self, group: &str) -> R<&LayerGroup> {
        let si = self.sprite_of_group(group)?;
        Ok(self.sprites[si].groups.iter().find(|g| g.id == group).unwrap())
    }

    /// Put `layers` (all in one sprite) into a new group named `name`; they gather next to the
    /// topmost of them. Returns the group id.
    pub fn group_layers(&mut self, layers: &[String], name: &str) -> R<String> {
        let first = layers.first().ok_or("no layers to group")?;
        let (si, _) = self.sprite_of_layer(first)?;
        for l in layers {
            if self.sprite_of_layer(l)?.0 != si {
                return Err("all layers of a group must be in the same sprite".into());
            }
        }
        let id = self.gen_id("group");
        let s = &mut self.sprites[si];
        let name = if name.is_empty() { format!("Group {}", s.groups.len() + 1) } else { name.to_string() };
        s.groups.push(LayerGroup { id: id.clone(), name, visible: true, locked: false, opacity: 1.0, collapsed: false });
        for l in &mut s.layers {
            if layers.contains(&l.id) {
                l.group = Some(id.clone());
            }
        }
        tidy(s);
        Ok(id)
    }

    /// Dissolve a group, keeping its layers where they are.
    pub fn ungroup(&mut self, group: &str) -> R<()> {
        let si = self.sprite_of_group(group)?;
        let s = &mut self.sprites[si];
        for l in &mut s.layers {
            if l.group.as_deref() == Some(group) {
                l.group = None;
            }
        }
        s.groups.retain(|g| g.id != group);
        Ok(())
    }

    /// Delete a group together with its layers.
    pub fn delete_group(&mut self, group: &str) -> R<()> {
        let si = self.sprite_of_group(group)?;
        let s = &mut self.sprites[si];
        s.layers.retain(|l| l.group.as_deref() != Some(group));
        s.groups.retain(|g| g.id != group);
        Ok(())
    }

    /// Change a group's name / visible / locked / opacity / collapsed from a JSON patch.
    pub fn update_group(&mut self, group: &str, patch: &Value) -> R<()> {
        let si = self.sprite_of_group(group)?;
        let g = self.sprites[si].groups.iter_mut().find(|g| g.id == group).unwrap();
        let mut v = serde_json::to_value(&*g).map_err(|e| e.to_string())?;
        if let (Value::Object(o), Value::Object(p)) = (&mut v, patch) {
            for (k, val) in p {
                if k != "id" {
                    o.insert(k.clone(), val.clone());
                }
            }
        }
        *g = serde_json::from_value(v).map_err(|e| format!("bad group update: {e}"))?;
        Ok(())
    }

    /// Move a layer one step up (`up`) or down. At the edge of its group it steps out of the
    /// group; next to a group it steps into it; otherwise it swaps with its neighbour.
    pub fn step_layer(&mut self, layer: &str, up: bool) -> R<()> {
        let (si, i) = self.sprite_of_layer(layer)?;
        let s = &mut self.sprites[si];
        let g = s.layers[i].group.clone();
        let j = if up { i + 1 } else { i.wrapping_sub(1) };
        let Some(next) = s.layers.get(j).map(|l| l.group.clone()) else {
            // top or bottom of the stack: leave the group if in one
            s.layers[i].group = None;
            tidy(s);
            return Ok(());
        };
        match (&g, &next) {
            (Some(_), n) if *n != g => s.layers[i].group = None,
            (None, Some(n)) => s.layers[i].group = Some(n.clone()),
            _ => s.layers.swap(i, j),
        }
        tidy(s);
        Ok(())
    }

    /// Move a whole group one step up or down, past the next layer or group.
    pub fn step_group(&mut self, group: &str, up: bool) -> R<()> {
        let si = self.sprite_of_group(group)?;
        let s = &mut self.sprites[si];
        let Some(first) = s.layers.iter().position(|l| l.group.as_deref() == Some(group)) else { return Ok(()) };
        let (a, b) = block(s, first);
        let n = b - a + 1;
        if up && b + 1 < s.layers.len() {
            let (_, c) = block(s, b + 1);
            s.layers[a..=c].rotate_left(n);
        } else if !up && a > 0 {
            let (d, _) = block(s, a - 1);
            s.layers[d..=b].rotate_right(n);
        }
        Ok(())
    }

    /// Drag and drop: put `layer` just above (`above`) or just below the layer `anchor`, in
    /// `group` (None: outside any group). Groups stay together.
    pub fn move_layer(&mut self, layer: &str, anchor: &str, above: bool, group: Option<String>) -> R<()> {
        if layer == anchor {
            return Ok(());
        }
        let (si, i) = self.sprite_of_layer(layer)?;
        if self.sprite_of_layer(anchor)?.0 != si {
            return Err("layers are in different sprites".into());
        }
        if let Some(g) = &group {
            if !self.sprites[si].groups.iter().any(|x| &x.id == g) {
                return Err(format!("no layer group '{g}'"));
            }
        }
        let s = &mut self.sprites[si];
        let mut l = s.layers.remove(i);
        let j = s.layers.iter().position(|x| x.id == anchor).expect("anchor");
        l.group = group;
        s.layers.insert(if above { j + 1 } else { j }, l);
        tidy(s);
        Ok(())
    }

    /// Drag and drop: move a whole group just above or below `anchor` (a layer; when that layer
    /// is in another group, next to that group as a whole).
    pub fn move_group(&mut self, group: &str, anchor: &str, above: bool) -> R<()> {
        let si = self.sprite_of_group(group)?;
        let s = &mut self.sprites[si];
        let Some(ai) = s.layers.iter().position(|l| l.id == anchor) else { return Err(format!("no layer '{anchor}' in this sprite")) };
        if s.layers[ai].group.as_deref() == Some(group) {
            return Ok(());
        }
        let moving: Vec<_> = s.layers.iter().filter(|l| l.group.as_deref() == Some(group)).cloned().collect();
        s.layers.retain(|l| l.group.as_deref() != Some(group));
        let ai = s.layers.iter().position(|l| l.id == anchor).expect("anchor");
        let (lo, hi) = block(s, ai);
        let at = if above { hi + 1 } else { lo };
        for (k, l) in moving.into_iter().enumerate() {
            s.layers.insert(at + k, l);
        }
        Ok(())
    }

    /// [`tidy`] every sprite.
    pub fn tidy_groups(&mut self) {
        for s in &mut self.sprites {
            if !s.groups.is_empty() || s.layers.iter().any(|l| l.group.is_some()) {
                tidy(s);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(p: &Project, sid: &str) -> Vec<String> {
        p.sprite(sid).unwrap().layers.iter().map(|l| format!("{}{}", l.name, if l.group.is_some() { "*" } else { "" })).collect()
    }

    #[test]
    fn grouping_gathers_steps_and_ungroups() {
        let mut p = Project::new("t");
        let sid = p.add_sprite("s", 32, 32);
        let ids: Vec<String> = ["a", "b", "c", "d"].iter().map(|n| p.add_layer(&sid, n).unwrap()).collect();
        // group a and c: they gather under the topmost (c), b stays outside
        let g = p.group_layers(&[ids[0].clone(), ids[2].clone()], "fx").unwrap();
        assert_eq!(names(&p, &sid), ["b", "a*", "c*", "d"]);
        // d steps down into the group, then out of its bottom
        p.step_layer(&ids[3], false).unwrap();
        assert_eq!(names(&p, &sid), ["b", "a*", "c*", "d*"]);
        p.step_layer(&ids[3], false).unwrap();
        p.step_layer(&ids[3], false).unwrap();
        p.step_layer(&ids[3], false).unwrap();
        assert_eq!(names(&p, &sid), ["b", "d", "a*", "c*"]);
        // the whole group moves past b
        p.step_group(&g, false).unwrap();
        p.step_group(&g, false).unwrap();
        assert_eq!(names(&p, &sid), ["a*", "c*", "b", "d"]);
        // group opacity and visibility reach the layers
        p.update_group(&g, &serde_json::json!({"opacity": 0.5, "visible": false})).unwrap();
        let s = p.sprite(&sid).unwrap();
        assert_eq!(s.layer_opacity(&s.layers[0]), 0.5);
        assert!(!s.layer_shown(&s.layers[1]) && s.layer_shown(&s.layers[2]));
        p.ungroup(&g).unwrap();
        assert_eq!(names(&p, &sid), ["a", "c", "b", "d"]);
        assert!(p.sprite(&sid).unwrap().groups.is_empty());
    }

    #[test]
    fn hidden_group_hides_its_layers_in_the_render() {
        let mut p = Project::new("t");
        let sid = p.add_sprite("s", 16, 16);
        let l = p.add_layer(&sid, "a").unwrap();
        let style = crate::model::Style { fill: crate::model::Color::parse("#ff0000").map(crate::model::Paint::Solid), ..Default::default() };
        p.add_item(&l, "r", crate::model::Shape::Rect { w: 16.0, h: 16.0, radius: 0.0, chamfer: 0.0 }, Some(style), crate::model::Transform::at(8.0, 8.0)).unwrap();
        let g = p.group_layers(&[l], "").unwrap();
        let px = |p: &Project| crate::render::render_sprite(p.sprite(&sid).unwrap(), 1.0).pixel(8, 8).unwrap().alpha();
        assert_eq!(px(&p), 255);
        p.update_group(&g, &serde_json::json!({"visible": false})).unwrap();
        assert_eq!(px(&p), 0);
    }

    #[test]
    fn layers_and_groups_move_by_drag_and_drop() {
        let mut p = Project::new("t");
        let sid = p.add_sprite("s", 32, 32);
        let ids: Vec<String> = ["a", "b", "c", "d", "e"].iter().map(|n| p.add_layer(&sid, n).unwrap()).collect();
        let g = p.group_layers(&[ids[1].clone(), ids[2].clone()], "fx").unwrap();
        assert_eq!(names(&p, &sid), ["a", "b*", "c*", "d", "e"]);
        // e dropped just above b, inside the group
        p.move_layer(&ids[4], &ids[1], true, Some(g.clone())).unwrap();
        assert_eq!(names(&p, &sid), ["a", "b*", "e*", "c*", "d"]);
        // c dropped below a, out of the group
        p.move_layer(&ids[2], &ids[0], false, None).unwrap();
        assert_eq!(names(&p, &sid), ["c", "a", "b*", "e*", "d"]);
        // the group dropped above d (the top), then below c (the bottom)
        p.move_group(&g, &ids[3], true).unwrap();
        assert_eq!(names(&p, &sid), ["c", "a", "d", "b*", "e*"]);
        p.move_group(&g, &ids[2], false).unwrap();
        assert_eq!(names(&p, &sid), ["b*", "e*", "c", "a", "d"]);
    }
}
