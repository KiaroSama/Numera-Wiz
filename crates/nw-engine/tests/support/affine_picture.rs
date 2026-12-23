//! Independently map reference pixels forward and compare the actual FFmpeg result.
use nw_domain::{
    preview::{HEIGHT, WIDTH},
    projects::{
        EntityId,
        effects::{AffinePlacement, ClipEffect, EnableKeyframe, PictureEffect, QuarterTurn},
    },
    time::Rational,
};
use nw_engine::Engine;
use std::path::Path;
use tokio_util::sync::CancellationToken;

fn id() -> EntityId {
    EntityId::parse(uuid::Uuid::new_v4().to_string()).unwrap()
}

fn forward_oracle(pixels: &[u8], rotation: QuarterTurn, (dx, dy): (i64, i64)) -> Vec<u8> {
    let (width, height) = (WIDTH as i64, HEIGHT as i64);
    let (turned_width, turned_height) = match rotation {
        QuarterTurn::Clockwise90 | QuarterTurn::Counterclockwise90 => (height, width),
        QuarterTurn::None | QuarterTurn::HalfTurn => (width, height),
    };
    let (margin_x, margin_y) = ((width - turned_width) / 2, (height - turned_height) / 2);
    let mut expected = [0, 0, 0, 255].repeat(WIDTH * HEIGHT);
    for (index, rgba) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = ((index % WIDTH) as i64, (index / WIDTH) as i64);
        let (turned_x, turned_y) = match rotation {
            QuarterTurn::None => (x, y),
            QuarterTurn::Clockwise90 => (height - 1 - y, x),
            QuarterTurn::Counterclockwise90 => (y, width - 1 - x),
            QuarterTurn::HalfTurn => (width - 1 - x, height - 1 - y),
        };
        let (u, v) = (turned_x + margin_x + dx, turned_y + margin_y + dy);
        if (0..width).contains(&u) && (0..height).contains(&v) {
            let at = 4 * (u + v * width) as usize;
            expected[at..at + 4].copy_from_slice(rgba);
        }
    }
    expected
}

pub(crate) async fn exercise(engine: &Engine, scratch: &Path, cancel: &CancellationToken) {
    let pixels = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).flat_map(move |x| [x as u8, y as u8, 193, (x ^ y) as u8]))
        .collect::<Vec<_>>();
    let activate = Rational::new(1, 4).unwrap();
    // Independently calculated pixel displacements for the 160 by 90 monitor.
    let cases = [
        (QuarterTurn::None, 156, -500, (2, -5)),
        (QuarterTurn::Clockwise90, 1250, 0, (20, 0)),
        (QuarterTurn::Counterclockwise90, -1250, 1000, (-20, 9)),
        (QuarterTurn::HalfTurn, 0, 0, (0, 0)),
    ];
    for (rotation, horizontal_basis_points, vertical_basis_points, delta) in cases {
        let stack = [ClipEffect {
            id: id(),
            effect: PictureEffect::Transform {
                placement: AffinePlacement {
                    rotation,
                    horizontal_basis_points,
                    vertical_basis_points,
                },
                bypass: false,
                enable_keys: vec![
                    EnableKeyframe {
                        id: id(),
                        source_time: Rational::ZERO,
                        enabled: false,
                    },
                    EnableKeyframe {
                        id: id(),
                        source_time: activate,
                        enabled: true,
                    },
                ],
            },
        }];
        let (unchanged, graph) = engine
            .effect_monitor_rgba(
                pixels.clone(),
                &stack,
                Rational::ZERO,
                scratch.into(),
                cancel.clone(),
            )
            .await
            .unwrap();
        assert_eq!(unchanged, pixels);
        assert!(graph.is_none());
        let (actual, graph) = engine
            .effect_monitor_rgba(
                pixels.clone(),
                &stack,
                activate,
                scratch.into(),
                cancel.clone(),
            )
            .await
            .unwrap();
        assert!(graph.is_some());
        assert_eq!(actual, forward_oracle(&pixels, rotation, delta));
    }
}
