//! Tool identifiers, groups, shortcuts, and status hints for the editing Tools rail.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolId {
    Selection,
    TrackSelectForward,
    TrackSelectBackward,
    Ripple,
    Rolling,
    RateStretch,
    Remix,
    Razor,
    Slip,
    Slide,
    Pen,
    Rectangle,
    Ellipse,
    Hand,
    Zoom,
    Type,
    VerticalType,
}

impl ToolId {
    pub(super) const GROUPS: [&'static [Self]; 9] = [
        &[Self::Selection],
        &[Self::TrackSelectForward, Self::TrackSelectBackward],
        &[Self::Ripple, Self::Rolling, Self::RateStretch, Self::Remix],
        &[Self::Razor],
        &[Self::Slip, Self::Slide],
        &[Self::Pen],
        &[Self::Rectangle, Self::Ellipse],
        &[Self::Hand, Self::Zoom],
        &[Self::Type, Self::VerticalType],
    ];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Selection => "Selection Tool",
            Self::TrackSelectForward => "Track Select Forward Tool",
            Self::TrackSelectBackward => "Track Select Backward Tool",
            Self::Ripple => "Ripple Edit Tool",
            Self::Rolling => "Rolling Edit Tool",
            Self::RateStretch => "Rate Stretch Tool",
            Self::Remix => "Remix Tool",
            Self::Razor => "Razor Tool",
            Self::Slip => "Slip Tool",
            Self::Slide => "Slide Tool",
            Self::Pen => "Pen Tool",
            Self::Rectangle => "Rectangle Tool",
            Self::Ellipse => "Ellipse Tool",
            Self::Hand => "Hand Tool",
            Self::Zoom => "Zoom Tool",
            Self::Type => "Type Tool",
            Self::VerticalType => "Vertical Type Tool",
        }
    }

    pub(super) const fn shortcut(self) -> &'static str {
        match self {
            Self::Selection => "V",
            Self::TrackSelectForward => "A",
            Self::TrackSelectBackward => "Shift+A",
            Self::Ripple => "B",
            Self::Rolling => "N",
            Self::RateStretch => "R",
            Self::Remix => "",
            Self::Razor => "C",
            Self::Slip => "Y",
            Self::Slide => "U",
            Self::Pen => "P",
            Self::Rectangle => "",
            Self::Ellipse => "",
            Self::Hand => "H",
            Self::Zoom => "Z",
            Self::Type => "T",
            Self::VerticalType => "",
        }
    }

    pub(super) const fn hint(self) -> &'static str {
        match self {
            Self::Selection => {
                "Click to select, or click in empty space and drag to marquee select. Use Shift, Alt, and Ctrl for other options."
            }
            Self::TrackSelectForward => {
                "Click to select all clips from that point forward on every unlocked track. Hold Shift for one track."
            }
            Self::TrackSelectBackward => {
                "Click to select all clips from that point backward on every unlocked track."
            }
            Self::Ripple => {
                "Drag a clip edge to trim and ripple downstream clips to close or open gaps."
            }
            Self::Rolling => "Drag the cut between two adjacent clips to move the edit point.",
            Self::RateStretch => {
                "Drag a clip edge to speed up or slow down the clip to fit the new duration."
            }
            Self::Remix => "Drag an audio clip edge to retarget its duration smoothly.",
            Self::Razor => {
                "Click a clip on the timeline to split it at that frame. Hold Shift to split all tracks."
            }
            Self::Slip => {
                "Drag inside a clip to shift its source In/Out points without moving it on the timeline."
            }
            Self::Slide => "Drag a clip horizontally to move it while trimming neighboring clips.",
            Self::Pen => "Click to add mask or opacity keyframes and adjust rubber-band curves.",
            Self::Rectangle => "Drag on the Program monitor to add a rectangle graphic layer.",
            Self::Ellipse => "Drag on the Program monitor to add an ellipse graphic layer.",
            Self::Hand => "Drag horizontally or vertically to pan the timeline viewport.",
            Self::Zoom => "Click to zoom in around the pointer. Hold Alt to zoom out (-).",
            Self::Type => "Click on the Program monitor to add horizontal title text.",
            Self::VerticalType => "Click on the Program monitor to add vertical title text.",
        }
    }
}
