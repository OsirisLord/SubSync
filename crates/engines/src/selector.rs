// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — deterministic automatic engine selection policy

//! Automatic engine selection with compatibility filtering and ordered fallbacks.

use crate::traits::SyncEngine;
use subsync_core::{EngineId, ReferenceKind};

/// Ordered execution plan produced by [`select_engines`].
#[derive(Debug, Clone)]
pub struct SelectionPlan {
    pub order: Vec<EngineId>,
    pub rationale: String,
    /// True when a user-requested engine was dropped from the plan because it
    /// is unavailable or incompatible with the reference kind.
    pub override_dropped: bool,
}

/// Rank available, compatible engines for `ref_kind`.
/// Honors an explicit `override_engine` by placing it first (when available & compatible).
/// A dropped override is reported in [`SelectionPlan::override_dropped`] so callers
/// can log the legacy "does not support subtitle references, falling back" notice.
#[must_use]
pub fn select_engines(
    engines: &[&dyn SyncEngine],
    ref_kind: ReferenceKind,
    override_engine: Option<EngineId>,
) -> SelectionPlan {
    let preferred_sequence: &[EngineId] = match ref_kind {
        ReferenceKind::Subtitle => &[EngineId::Alass, EngineId::Ffsubsync],
        ReferenceKind::Video => &[EngineId::Alass, EngineId::Ffsubsync],
        ReferenceKind::Audio => &[EngineId::Ffsubsync, EngineId::Alass],
    };

    let mut chosen = Vec::new();
    let mut override_dropped = false;
    if let Some(ov) = override_engine {
        if engines
            .iter()
            .any(|e| e.id() == ov && e.is_available() && e.capabilities().supports(ref_kind))
        {
            chosen.push(ov);
        } else {
            override_dropped = true;
        }
    }

    for id in preferred_sequence {
        if chosen.contains(id) {
            continue;
        }
        if engines
            .iter()
            .any(|e| e.id() == *id && e.is_available() && e.capabilities().supports(ref_kind))
        {
            chosen.push(*id);
        }
    }

    let rationale = match (override_engine, chosen.first()) {
        (Some(ov), Some(first)) if *first == ov => {
            format!("User override selected engine `{ov}` for {ref_kind:?} reference.")
        }
        (_, Some(first)) => format!(
            "Selected `{first}` automatically for {ref_kind:?} reference (fallback order: {chosen:?})."
        ),
        (_, None) => format!("No available compatible engine found for {ref_kind:?} reference."),
    };
    let rationale = match override_engine {
        Some(dropped) if override_dropped => format!(
            "{dropped} is unavailable or does not support {ref_kind:?} files as reference; falling back. {rationale}"
        ),
        _ => rationale,
    };

    SelectionPlan {
        order: chosen,
        rationale,
        override_dropped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::{EngineCapabilities, EngineError, SyncRequest};
    use std::sync::atomic::AtomicBool;
    use subsync_core::SyncOutcome;

    struct MockEngine {
        id: EngineId,
        avail: bool,
        caps: EngineCapabilities,
    }

    impl SyncEngine for MockEngine {
        fn id(&self) -> EngineId {
            self.id
        }
        fn stage(&self) -> &'static str {
            "mock"
        }
        fn capabilities(&self) -> EngineCapabilities {
            self.caps
        }
        fn is_available(&self) -> bool {
            self.avail
        }
        fn availability_detail(&self) -> String {
            "mock".into()
        }
        fn synchronize(
            &self,
            _r: &SyncRequest,
            _c: &AtomicBool,
        ) -> Result<SyncOutcome, EngineError> {
            Err(EngineError::Cancelled)
        }
    }

    #[test]
    fn prefers_alass_for_subtitle_ref_and_ffsubsync_for_audio_ref() {
        let alass = MockEngine {
            id: EngineId::Alass,
            avail: true,
            caps: EngineCapabilities {
                supports_video_ref: true,
                supports_audio_ref: false,
                supports_subtitle_ref: true,
                supports_framerate_search: true,
            },
        };
        let ffs = MockEngine {
            id: EngineId::Ffsubsync,
            avail: true,
            caps: EngineCapabilities {
                supports_video_ref: true,
                supports_audio_ref: true,
                supports_subtitle_ref: false,
                supports_framerate_search: true,
            },
        };
        let list: [&dyn SyncEngine; 2] = [&alass, &ffs];

        let sub_plan = select_engines(&list, ReferenceKind::Subtitle, None);
        assert_eq!(sub_plan.order, vec![EngineId::Alass]);

        let audio_plan = select_engines(&list, ReferenceKind::Audio, None);
        assert_eq!(audio_plan.order, vec![EngineId::Ffsubsync]);

        let vid_plan = select_engines(&list, ReferenceKind::Video, None);
        assert_eq!(vid_plan.order, vec![EngineId::Alass, EngineId::Ffsubsync]);
    }

    #[test]
    fn incompatible_override_is_dropped_with_fallback_notice() {
        let alass = MockEngine {
            id: EngineId::Alass,
            avail: true,
            caps: EngineCapabilities {
                supports_video_ref: true,
                supports_audio_ref: false,
                supports_subtitle_ref: true,
                supports_framerate_search: true,
            },
        };
        let ffs = MockEngine {
            id: EngineId::Ffsubsync,
            avail: true,
            caps: EngineCapabilities {
                supports_video_ref: true,
                supports_audio_ref: true,
                supports_subtitle_ref: false,
                supports_framerate_search: true,
            },
        };
        let list: [&dyn SyncEngine; 2] = [&alass, &ffs];

        // ffsubsync does not support subtitle references: upstream falls back
        // to the default engine and logs a notice.
        let plan = select_engines(&list, ReferenceKind::Subtitle, Some(EngineId::Ffsubsync));
        assert_eq!(plan.order, vec![EngineId::Alass]);
        assert!(plan.override_dropped);
        assert!(plan.rationale.contains("does not support Subtitle"));
        assert!(plan.rationale.contains("falling back"));

        // An unavailable override is also dropped.
        let missing = MockEngine {
            id: EngineId::Alass,
            avail: false,
            caps: EngineCapabilities {
                supports_video_ref: true,
                supports_audio_ref: false,
                supports_subtitle_ref: true,
                supports_framerate_search: true,
            },
        };
        let list: [&dyn SyncEngine; 2] = [&missing, &ffs];
        let plan = select_engines(&list, ReferenceKind::Video, Some(EngineId::Alass));
        assert_eq!(plan.order, vec![EngineId::Ffsubsync]);
        assert!(plan.override_dropped);

        // A compatible override is honored (still followed by the fallback
        // chain) without any fallback notice.
        let list: [&dyn SyncEngine; 2] = [&alass, &ffs];
        let plan = select_engines(&list, ReferenceKind::Video, Some(EngineId::Ffsubsync));
        assert_eq!(plan.order.first(), Some(&EngineId::Ffsubsync));
        assert!(!plan.override_dropped);
        assert!(plan.rationale.contains("User override"));
    }
}
