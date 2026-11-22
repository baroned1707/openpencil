//! Reuse one layout scene while the live document does not change.
//!
//! Every geometry pass and scan asks for the resolved layout of the active
//! page, and a whole-page layout of a very large page costs hundreds of
//! milliseconds. The per-root repair loops (`repair_scope::contract_sweep`, the
//! cleanup driver) ask once per root and pass, so on a page with hundreds of
//! roots that is thousands of identical rebuilds of an unchanged document.
//!
//! [`with_layout_memo`] names the ONE live state a scope works on. Inside it,
//! [`active_page_scene`] of that same state returns the cached scene while the
//! scene inputs are unchanged (the same key the host's `SceneBuildCache` uses:
//! document generation + revision, active page, authored-geometry latch,
//! resolved variables, font generation). Any other state (a scratch clone a
//! pass edits in place) always gets a fresh build and is never remembered,
//! because a clone shares the original's revision while its content differs.
//!
//! Soundness rests on the editor's contract that every content change bumps
//! the revision (`mark_document_changed`). Open the scope only around code
//! that reaches the state through `DocSink::apply` or reads it; never around
//! the direct passes that rewrite nodes in place.

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use jian_scene::layout_scene::LayoutScene;
use op_editor_core::EditorState;
use op_pen_loader::SceneBuildCache;

/// Identity of the one live state a memo scope serves: its address. A token
/// rather than a borrow, so the scope's body may keep editing the state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveState(usize);

impl LiveState {
    pub fn of(state: &EditorState) -> Self {
        Self(state as *const EditorState as usize)
    }
}

struct Memo {
    live: LiveState,
    cache: SceneBuildCache,
    /// The whole-page scene for `cache`'s inputs.
    page_scene: Option<Rc<LayoutScene>>,
    /// The top-level root the per-root passes work on right now, if any
    /// ([`with_root_focus`]), and its single-root scene with the
    /// `(generation, revision)` it was built at.
    focus: Option<String>,
    focus_scene: Option<(u64, u64, String, Rc<LayoutScene>)>,
    /// The scene served last; `derived` belongs to it.
    current: Option<Rc<LayoutScene>>,
    /// Values derived from `current` (a rect map per id), dropped whenever a
    /// different scene is served.
    derived: HashMap<TypeId, Rc<dyn Any>>,
    /// Scene builds done through this scope (tests read it).
    builds: usize,
}

thread_local! {
    static MEMO: RefCell<Option<Memo>> = const { RefCell::new(None) };
}

/// Run `body` with scene reuse enabled for `live`. Scopes do not nest: an
/// inner call keeps the outer scope (and its state) as is.
pub fn with_layout_memo<R>(live: LiveState, body: impl FnOnce() -> R) -> R {
    struct Clear(bool);
    impl Drop for Clear {
        fn drop(&mut self) {
            if self.0 {
                MEMO.with(|memo| *memo.borrow_mut() = None);
            }
        }
    }
    let opened = MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        if memo.is_some() {
            return false;
        }
        *memo = Some(Memo {
            live,
            cache: SceneBuildCache::new(),
            page_scene: None,
            focus: None,
            focus_scene: None,
            current: None,
            derived: HashMap::new(),
            builds: 0,
        });
        true
    });
    let _clear = Clear(opened);
    body()
}

/// While `body` runs, scene requests for the live state answer a scene that
/// holds only the top-level root `root_id` (laid out by itself, exactly as in
/// the whole-page scene) instead of the whole page.
///
/// For the per-root repair loops: each pass reads and fixes one root, and a
/// repair in it used to cost a rebuild of every other root too. Only valid
/// around passes that look at nothing outside their root; without a memo
/// scope it does nothing.
pub fn with_root_focus<R>(root_id: &str, body: impl FnOnce() -> R) -> R {
    struct Restore(Option<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let previous = self.0.take();
            MEMO.with(|memo| {
                if let Some(memo) = memo.borrow_mut().as_mut() {
                    memo.focus = previous;
                }
            });
        }
    }
    let previous = MEMO.with(|memo| {
        memo.borrow_mut()
            .as_mut()
            .map(|memo| memo.focus.replace(root_id.to_string()))
    });
    let _restore = previous.map(Restore);
    body()
}

/// The resolved layout of `state`'s active page: the cached scene when `state`
/// is the scope's live state and nothing it depends on changed, else a fresh
/// build (equal to `op_pen_loader::editor_state_to_active_page_layout_scene`).
///
/// Once the request's budget is spent ([`crate::work_budget`]) every call
/// answers an empty scene without building: the passes that still run find
/// nothing and fall through, so a stopped request drains in milliseconds
/// instead of paying one more whole-page layout per remaining pass.
pub fn active_page_scene(state: &EditorState) -> Rc<LayoutScene> {
    if !crate::work_budget::check() {
        return Rc::new(LayoutScene::default());
    }
    let served = MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        let memo = memo.as_mut()?;
        if memo.live != LiveState::of(state) {
            return None;
        }
        let scene = match memo.focus.clone() {
            Some(root_id) => {
                let key = (state.document_generation(), state.document_revision());
                match &memo.focus_scene {
                    Some((generation, revision, id, scene))
                        if (*generation, *revision) == key && *id == root_id =>
                    {
                        Rc::clone(scene)
                    }
                    _ => {
                        let scene = Rc::new(
                            op_pen_loader::editor_state_to_active_page_root_layout_scene(
                                state, &root_id,
                            ),
                        );
                        memo.builds += 1;
                        memo.focus_scene = Some((key.0, key.1, root_id, Rc::clone(&scene)));
                        scene
                    }
                }
            }
            None => {
                if let Some(scene) = memo.cache.maybe_rebuild(state) {
                    memo.page_scene = Some(Rc::new(scene));
                    memo.builds += 1;
                }
                memo.page_scene.clone()?
            }
        };
        if !memo.current.as_ref().is_some_and(|c| Rc::ptr_eq(c, &scene)) {
            memo.derived.clear();
            memo.current = Some(Rc::clone(&scene));
        }
        Some(scene)
    });
    served.unwrap_or_else(|| {
        Rc::new(op_pen_loader::editor_state_to_active_page_layout_scene(
            state,
        ))
    })
}

/// A value computed from `state`'s active-page scene (typically a map of
/// resolved rects by node id), kept for as long as the live state's scene is.
///
/// Walking a 30k-node scene into a `HashMap<String, _>` costs milliseconds, and
/// the per-root passes did it once per root. Keyed by the value's type: two
/// derivations that must coexist need two types. A state that is not the
/// scope's live one is computed fresh every time.
pub fn derived<T: 'static>(state: &EditorState, build: impl FnOnce(&LayoutScene) -> T) -> Rc<T> {
    let scene = active_page_scene(state);
    let is_current = |memo: &Memo| {
        memo.live == LiveState::of(state)
            && memo.current.as_ref().is_some_and(|c| Rc::ptr_eq(c, &scene))
    };
    let cached = MEMO.with(|memo| {
        let memo = memo.borrow();
        let memo = memo.as_ref().filter(|memo| is_current(memo))?;
        memo.derived.get(&TypeId::of::<T>()).cloned()
    });
    if let Some(value) = cached.and_then(|value| value.downcast::<T>().ok()) {
        return value;
    }
    let value = Rc::new(build(&scene));
    MEMO.with(|memo| {
        if let Some(memo) = memo.borrow_mut().as_mut().filter(|memo| is_current(memo)) {
            memo.derived.insert(TypeId::of::<T>(), value.clone());
        }
    });
    value
}

/// How many scenes the current scope has built (0 outside a scope).
pub fn scope_builds() -> usize {
    MEMO.with(|memo| memo.borrow().as_ref().map_or(0, |memo| memo.builds))
}

#[cfg(test)]
mod tests {
    use super::*;
    use op_editor_core::{EditorCommand, EditorState, NodeId};

    fn state_with_two_rects() -> EditorState {
        let doc = jian_ops_schema::load_str(
            r#"{"version":"1.0.0","children":[
              {"type":"rectangle","id":"a","name":"a","x":0,"y":0,"width":40,"height":20},
              {"type":"rectangle","id":"b","name":"b","x":100,"y":0,"width":40,"height":20}]}"#,
        )
        .expect("doc");
        EditorState::from_document(doc.value)
    }

    fn width_of(scene: &LayoutScene, id: &str) -> f32 {
        scene
            .active_page()
            .and_then(|page| page.find(id))
            .map(|node| node.bounds.size.x)
            .expect("node in scene")
    }

    fn widen(state: &mut EditorState, id: &str, width: i32) {
        assert!(state.apply(EditorCommand::UpdateNode {
            node_id: NodeId::new(id.to_string()),
            x: None,
            y: None,
            width: Some(width),
            height: None,
            name: None,
            fill_hex: None,
            page_id: None,
        }));
    }

    /// Invariant: inside a scope the live state's scene is built once while the
    /// document is unchanged, and the scope is gone afterwards.
    #[test]
    fn live_state_scene_is_reused_until_the_document_changes() {
        let state = state_with_two_rects();
        with_layout_memo(LiveState::of(&state), || {
            let first = active_page_scene(&state);
            let second = active_page_scene(&state);
            assert!(Rc::ptr_eq(&first, &second));
            assert_eq!(scope_builds(), 1);
        });
        assert_eq!(scope_builds(), 0, "the scope is gone");
    }

    /// Invariant: a changed document gets a fresh scene, never the cached one.
    #[test]
    fn an_applied_command_invalidates_the_cached_scene() {
        let mut state = state_with_two_rects();
        with_layout_memo(LiveState::of(&state), || {
            let before = active_page_scene(&state);
            assert_eq!(width_of(&before, "a"), 40.0);
            widen(&mut state, "a", 90);
            let after = active_page_scene(&state);
            assert!(!Rc::ptr_eq(&before, &after));
            assert_eq!(width_of(&after, "a"), 90.0);
            assert_eq!(scope_builds(), 2);
        });
    }

    /// Invariant: a clone is never served from (or stored in) the memo, even
    /// though it carries the live state's generation and revision: a pass may
    /// edit a scratch clone in place without bumping its revision.
    #[test]
    fn a_scratch_clone_always_gets_a_fresh_build() {
        let state = state_with_two_rects();
        with_layout_memo(LiveState::of(&state), || {
            let live_scene = active_page_scene(&state);
            let scratch = state.clone();
            let scratch_scene = active_page_scene(&scratch);
            assert!(!Rc::ptr_eq(&live_scene, &scratch_scene));
            assert_eq!(scope_builds(), 1, "the clone's build is not counted");
        });
    }

    /// Invariant: under a root focus the live state's scene holds that root
    /// alone, with the bounds the whole-page scene gives it; leaving the focus
    /// brings the whole page back.
    #[test]
    fn root_focus_serves_one_root_with_unchanged_bounds() {
        let state = state_with_two_rects();
        with_layout_memo(LiveState::of(&state), || {
            let whole = active_page_scene(&state);
            let focused = with_root_focus("b", || active_page_scene(&state));
            let page = focused.active_page().expect("page");
            assert!(page.find("a").is_none());
            let bounds =
                |scene: &LayoutScene| scene.active_page().unwrap().find("b").unwrap().bounds;
            assert_eq!(bounds(&focused), bounds(&whole));
            assert!(active_page_scene(&state)
                .active_page()
                .unwrap()
                .find("a")
                .is_some());
        });
    }

    /// Invariant: a value derived from a scene is computed once per scene.
    #[test]
    fn derived_values_are_reused_until_the_scene_changes() {
        let mut state = state_with_two_rects();
        with_layout_memo(LiveState::of(&state), || {
            let calls = std::cell::Cell::new(0);
            let count = |state: &EditorState| {
                derived(state, |scene| {
                    calls.set(calls.get() + 1);
                    scene.active_page().map_or(0, |page| page.children.len())
                })
            };
            assert_eq!(*count(&state), 2);
            assert_eq!(*count(&state), 2);
            assert_eq!(calls.get(), 1);
            widen(&mut state, "a", 90);
            count(&state);
            assert_eq!(calls.get(), 2);
        });
    }
}
