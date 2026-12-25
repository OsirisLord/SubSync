// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — deterministic automatic engine selection policy

//! Automatic engine selection with compatibility filtering and ordered fallbacks.

use crate::traits::SyncEngine;
use subsync_core::{EngineId, ReferenceKind};

/// Match Python `platform.system()` names used in legacy `NO_EXECUTABLE_FOUND`.
fn platform_os_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "Darwin",
        "linux" => "Linux",
        other => other,
    }
}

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
        ReferenceKind::Subtitle | ReferenceKind::Video => &[EngineId::Alass, EngineId::Ffsubsync],
        ReferenceKind::Audio => &[EngineId::Ffsubsync, EngineId::Alass],
    };

    let mut chosen = Vec::new();
    let mut override_dropped = false;
    let mut fatal_reason: Option<String> = None;
    if let Some(ov) = override_engine {
        match engines.iter().find(|e| e.id() == ov) {
            None => {
                fatal_reason = Some(format!("Unknown sync tool: {ov}"));
            }
            Some(engine) if !engine.capabilities().supports(ref_kind) => {
                override_dropped = true;
            }
            Some(engine) if !engine.is_available() => {
                // Legacy `run_sync` gates executable presence and fails with
                // `NO_EXECUTABLE_FOUND` instead of silently changing tools.
                fatal_reason = Some(format!(
                    "No executable found for {ov} on {}",
                    platform_os_name()
                ));
            }
            Some(engine) if !engine.is_available_for(ref_kind) => {
                fatal_reason = Some(format!(
                    "No executable found for {ov} on {} ({})",
                    platform_os_name(),
                    engine.availability_detail()
                ));
            }
            Some(_) => chosen.push(ov),
        }
    }

    if fatal_reason.is_none() {
        for id in preferred_sequence {
            if chosen.contains(id) {
                continue;
            }
            if engines
                .iter()
                .any(|e| e.id() == *id && e.is_available_for(ref_kind))
            {
                chosen.push(*id);
            }
        }
    }

    let rationale = if let Some(reason) = fatal_reason {
        reason
    } else if override_dropped {
        if let Some(dropped) = override_engine {
            let fallback = chosen
                .first()
                .copied()
                .unwrap_or(EngineId::Ffsubsync)
                .as_str();
            if ref_kind == ReferenceKind::Subtitle {
                format!(
                    "{dropped} does not support subtitle files as reference. Falling back to {fallback}."
                )
            } else {
                format!(
                    "{dropped} does not support {ref_kind:?} files as reference. Falling back to {fallback}."
                )
            }
        } else {
            "No available compatible engine found".into()
        }
    } else {
        match (override_engine, chosen.first()) {
            (Some(ov), Some(first)) if *first == ov => {
                format!("User override selected engine `{ov}` for {ref_kind:?} reference.")
            }
            (_, Some(first)) => format!(
                "Selected `{first}` automatically for {ref_kind:?} reference (fallback order: {chosen:?})."
            ),
            (_, None) => {
                format!("No available compatible engine found for {ref_kind:?} reference.")
            }
        }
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

    struct RefAwareMockEngine {
        id: EngineId,
        available_for_audio: bool,
        caps: EngineCapabilities,
    }

    impl SyncEngine for RefAwareMockEngine {
        fn id(&self) -> EngineId {
            self.id
        }
        fn stage(&self) -> &'static str {
            "mock-ref-aware"
        }
        fn capabilities(&self) -> EngineCapabilities {
            self.caps
        }
        fn is_available(&self) -> bool {
            true
        }
        fn availability_detail(&self) -> String {
            "audio codec needs ffmpeg".into()
        }
        fn is_available_for(&self, ref_kind: ReferenceKind) -> bool {
            match ref_kind {
                ReferenceKind::Audio | ReferenceKind::Video => self.available_for_audio,
                ReferenceKind::Subtitle => self.caps.supports_subtitle_ref,
            }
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
    fn reference_aware_availability_keeps_subtitle_sync_without_audio_tools() {
        let native = RefAwareMockEngine {
            id: EngineId::Ffsubsync,
            available_for_audio: false,
            caps: EngineCapabilities {
                supports_video_ref: true,
                supports_audio_ref: true,
                supports_subtitle_ref: true,
                supports_framerate_search: true,
            },
        };
        let list: [&dyn SyncEngine; 1] = [&native];

        let subtitle_plan = select_engines(&list, ReferenceKind::Subtitle, None);
        assert_eq!(subtitle_plan.order, vec![EngineId::Ffsubsync]);

        let audio_plan = select_engines(&list, ReferenceKind::Audio, None);
        assert!(audio_plan.order.is_empty());

        // An explicit audio override still fails honestly instead of silently switching.
        let override_plan = select_engines(&list, ReferenceKind::Audio, Some(EngineId::Ffsubsync));
        assert!(override_plan.order.is_empty());
        assert!(override_plan.rationale.contains("audio codec needs ffmpeg"));
    }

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

        // ffsubsync does not support subtitle references: fall back with the
        // legacy notice wording.
        let plan = select_engines(&list, ReferenceKind::Subtitle, Some(EngineId::Ffsubsync));
        assert_eq!(plan.order, vec![EngineId::Alass]);
        assert!(plan.override_dropped);
        assert_eq!(
            plan.rationale,
            "ffsubsync does not support subtitle files as reference. Falling back to alass."
        );

        // An unavailable override fails with legacy NO_EXECUTABLE_FOUND.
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
        assert!(plan.order.is_empty());
        assert!(
            plan.rationale
                .starts_with("No executable found for alass on")
        );
        assert!(!plan.override_dropped);

        // A compatible override is honored (still followed by the fallback
        // chain) without any fallback notice.
        let list: [&dyn SyncEngine; 2] = [&alass, &ffs];
        let plan = select_engines(&list, ReferenceKind::Video, Some(EngineId::Ffsubsync));
        assert_eq!(plan.order.first(), Some(&EngineId::Ffsubsync));
        assert!(!plan.override_dropped);
        assert!(plan.rationale.contains("User override"));
    }
}
