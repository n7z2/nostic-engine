//! A widget's elements found by their path: the child's place in its parent at
//! each step from the root, so `[]` is the root and `[2, 0]` the first child of
//! the root's third. A shown part knows its path ([`super::WidgetPart`]), so a
//! change made from code reaches the copy that's drawn.

use super::{Element, ElementKind, Widget};

impl Widget {
    /// The element at `path`.
    pub fn get(&self, path: &[usize]) -> Option<&Element> {
        path.iter().try_fold(&self.root, |element, &i| element.children.get(i))
    }

    pub fn get_mut(&mut self, path: &[usize]) -> Option<&mut Element> {
        path.iter().try_fold(&mut self.root, |element, &i| element.children.get_mut(i))
    }
}

impl ElementKind {
    /// Panels, borders, buttons, images, bars and overlays hold other elements;
    /// text and the controls you type in or drag don't.
    pub fn holds_children(&self) -> bool {
        !matches!(self, ElementKind::Text(_) | ElementKind::CheckBox(_) | ElementKind::Slider(_) | ElementKind::TextBox(_))
    }

    /// Its name in warnings: "Horizontal Box".
    pub fn label(&self) -> &'static str {
        match self {
            ElementKind::Canvas => "Canvas",
            ElementKind::HorizontalBox { .. } => "Horizontal Box",
            ElementKind::VerticalBox { .. } => "Vertical Box",
            ElementKind::Overlay => "Overlay",
            ElementKind::Text(_) => "Text",
            ElementKind::Image { .. } => "Image",
            ElementKind::Border { .. } => "Border",
            ElementKind::Spacer => "Spacer",
            ElementKind::ProgressBar { .. } => "Progress Bar",
            ElementKind::Grid { .. } => "Grid",
            ElementKind::ScrollBox { .. } => "Scroll Box",
            ElementKind::Button(_) => "Button",
            ElementKind::CheckBox(_) => "Check Box",
            ElementKind::Slider(_) => "Slider",
            ElementKind::TextBox(_) => "Text Box",
            ElementKind::Model(_) => "Model",
        }
    }
}
