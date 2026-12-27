use gpui::prelude::*;
use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels,
    StyleRefinement, Svg, Transformation, Window, px, svg,
};

macro_rules! icons {
    ($($variant:ident => $file:literal),* $(,)?) => {
        /// The icons Relay ships (Lucide, ISC license).
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum IconName {
            $($variant),*
        }

        impl IconName {
            fn bytes(self) -> &'static [u8] {
                match self {
                    $(IconName::$variant => include_bytes!(concat!("../../../assets/icons/", $file, ".svg"))),*
                }
            }
        }
    };
}

icons! {
    ArrowUpDown => "arrow-up-down",
    Box => "box",
    Braces => "braces",
    Check => "check",
    ChevronDown => "chevron-down",
    ChevronRight => "chevron-right",
    ChevronsUpDown => "chevrons-up-down",
    Circle => "circle",
    CircleAlert => "circle-alert",
    CircleCheck => "circle-check",
    CircleX => "circle-x",
    Clock => "clock",
    Code => "code",
    Columns2 => "columns-2",
    Command => "command",
    Copy => "copy",
    CopyPlus => "copy-plus",
    CornerDownLeft => "corner-down-left",
    Download => "download",
    Ellipsis => "ellipsis",
    ExternalLink => "external-link",
    Eye => "eye",
    EyeOff => "eye-off",
    File => "file",
    FilePlus => "file-plus",
    FileText => "file-text",
    Filter => "filter",
    FlaskConical => "flask-conical",
    Folder => "folder",
    FolderOpen => "folder-open",
    FolderPlus => "folder-plus",
    Globe => "globe",
    GripVertical => "grip-vertical",
    History => "history",
    Import => "import",
    Info => "info",
    KeyRound => "key-round",
    Keyboard => "keyboard",
    Layers => "layers",
    List => "list",
    Loader => "loader",
    Lock => "lock",
    Maximize => "maximize",
    Minus => "minus",
    Palette => "palette",
    PanelBottom => "panel-bottom",
    PanelLeft => "panel-left",
    Pencil => "pencil",
    Pin => "pin",
    Play => "play",
    Plus => "plus",
    Puzzle => "puzzle",
    RefreshCw => "refresh-cw",
    Rows2 => "rows-2",
    Save => "save",
    Search => "search",
    Send => "send",
    Server => "server",
    Settings => "settings",
    SlidersHorizontal => "sliders-horizontal",
    Square => "square",
    Star => "star",
    Terminal => "terminal",
    Trash2 => "trash-2",
    TriangleAlert => "triangle-alert",
    Upload => "upload",
    Variable => "variable",
    WrapText => "wrap-text",
    X => "x",
    Zap => "zap",
}

/// An SVG icon drawn in the text color it inherits.
///
/// GPUI's `svg()` only paints with a color set on the element itself. This
/// wrapper fills that in from the surrounding text style at paint time, so
/// an icon follows its parent's color, hover included.
pub struct Icon {
    svg: Svg,
}

impl Icon {
    pub fn with_transformation(mut self, transformation: Transformation) -> Self {
        self.svg = self.svg.with_transformation(transformation);
        self
    }
}

impl Styled for Icon {
    fn style(&mut self) -> &mut StyleRefinement {
        self.svg.style()
    }
}

impl Element for Icon {
    type RequestLayoutState = <Svg as Element>::RequestLayoutState;
    type PrepaintState = <Svg as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.svg)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.svg.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.svg.prepaint(id, inspector_id, bounds, state, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.svg.style().text.color.is_none() {
            self.svg.style().text.color = Some(window.text_style().color);
        }
        self.svg.paint(id, inspector_id, bounds, state, prepaint, window, cx)
    }
}

/// A 14px icon in the current text color.
pub fn icon(name: IconName) -> Icon {
    icon_sized(name, relay_theme::layout::ICON)
}

pub fn icon_sized(name: IconName, size: f32) -> Icon {
    Icon { svg: svg().data(name.bytes()).flex_none().size(px(size)) }
}
