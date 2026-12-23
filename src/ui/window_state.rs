use crate::settings::{config_path, read_config_section, write_config_sections};
use egui::{Context, Rect, ViewportBuilder, ViewportCommand};

#[derive(Default)]
pub struct WindowState {
    normal: Option<Rect>,
    maximized: bool,
    first: bool,
    tracked: bool,
}

impl WindowState {
    pub fn load() -> Self {
        let values = config_path()
            .and_then(|p| read_config_section(&p, "Window"))
            .unwrap_or_default();
        Self::from_values(&values)
    }

    fn from_values(values: &[(String, String)]) -> Self {
        let get = |key: &str| {
            values
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str())
        };
        let number = |key| get(key)?.parse::<f32>().ok().filter(|n| n.is_finite());
        let normal = (|| {
            let size = egui::vec2(number("width")?, number("height")?);
            (size.x >= 640. && size.y >= 480.).then_some(Rect::from_min_size(
                egui::pos2(number("x")?, number("y")?),
                size,
            ))
        })();
        Self {
            normal,
            maximized: get("maximized") == Some("true"),
            first: true,
            tracked: false,
        }
    }

    pub fn viewport(&self) -> ViewportBuilder {
        let builder = ViewportBuilder::default();
        match self.normal {
            Some(rect) => builder.with_position(rect.min).with_inner_size(rect.size()),
            None => builder.with_inner_size([1280., 720.]),
        }
    }

    pub fn track(&mut self, ctx: &Context) {
        self.tracked = true;
        if std::mem::take(&mut self.first) && self.maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            return;
        }
        ctx.input(|i| {
            let v = i.viewport();
            if v.minimized == Some(true) || v.fullscreen == Some(true) {
                return;
            }
            self.maximized = v.maximized.unwrap_or(self.maximized);
            if !self.maximized {
                if let (Some(outer), Some(inner)) = (v.outer_rect, v.inner_rect) {
                    if inner.width() >= 640. && inner.height() >= 480. {
                        self.normal = Some(Rect::from_min_size(outer.min, inner.size()));
                    }
                }
            }
        });
    }
}

impl Drop for WindowState {
    fn drop(&mut self) {
        if !self.tracked {
            return;
        }
        let Some(path) = config_path() else { return };
        let mut values = vec![("maximized".into(), self.maximized.to_string())];
        if let Some(r) = self.normal {
            for (key, value) in [
                ("x", r.min.x),
                ("y", r.min.y),
                ("width", r.width()),
                ("height", r.height()),
            ] {
                values.push((key.into(), value.to_string()));
            }
        }
        write_config_sections(&path, &[("Window", values)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restores_normal_bounds_and_preserves_maximized_state() {
        let mut values = [
            ("x", "-1200"),
            ("y", "20"),
            ("width", "900"),
            ("height", "600"),
            ("maximized", "true"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()));
        let state = WindowState::from_values(&values);
        assert!(state.maximized);
        assert_eq!(state.normal.unwrap().min, egui::pos2(-1200., 20.));
        for invalid in ["NaN", "160", "inf"] {
            values[2].1 = invalid.into();
            assert!(WindowState::from_values(&values).normal.is_none());
        }
    }
}
