//! Shared timeline zoom-around-cursor anchor helper used by the reference Editing workspace.

pub(super) fn zoom_around_cursor(
    zoom: &mut f32,
    scroll_x: &mut f32,
    cursor_offset_x: f32,
    factor: f32,
) {
    let old_zoom = (*zoom).clamp(0.25, 8.0);
    let new_zoom = (old_zoom * factor).clamp(0.25, 8.0);
    let anchor_sec = (*scroll_x + cursor_offset_x.max(0.0)) / (48.0 * old_zoom);
    *zoom = new_zoom;
    *scroll_x = (anchor_sec * 48.0 * new_zoom - cursor_offset_x.max(0.0)).max(0.0);
}
