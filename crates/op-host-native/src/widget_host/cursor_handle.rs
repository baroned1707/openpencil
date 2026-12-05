//! Resize-cursor choice for a selection handle — split out of `widget_host.rs`.

use jian_core::CursorHint;
use op_editor_ui::widgets::SelectionHandle;

/// Map a selection handle to its resize cursor. Stays host-side because it
/// depends on the OP `SelectionHandle` type, which is not a jian-atomic concern.
pub(in crate::widget_host) fn cursor_for_handle(h: SelectionHandle) -> CursorHint {
    match h {
        SelectionHandle::Left | SelectionHandle::Right => CursorHint::ResizeEw,
        SelectionHandle::Top | SelectionHandle::Bottom => CursorHint::ResizeNs,
        SelectionHandle::TopLeft | SelectionHandle::BottomRight => CursorHint::ResizeNwse,
        SelectionHandle::TopRight | SelectionHandle::BottomLeft => CursorHint::ResizeNesw,
    }
}
