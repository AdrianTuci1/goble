//! The app-side view of telemetry consent.
//!
//! The telemetry layer owns the real switch (`~/.goble/telemetry.json`, the
//! environment overrides and the upload worker). The app keeps copies for the
//! surfaces that draw it — the onboarding step, the Profile switch and the
//! Settings General row — and this module is the one place that copies the live
//! value into them, so toggling or resetting shows immediately without a
//! restart.

use std::sync::Arc;

use goble_telemetry::{Consent, ConsentSource, Telemetry};

use crate::state::UiState;

impl UiState {
    /// The telemetry handle this process uses: a test override, or the
    /// process-wide handle installed at launch.
    pub fn telemetry_handle(&self) -> Option<Arc<Telemetry>> {
        self.telemetry_override.clone().or_else(goble_telemetry::global)
    }

    /// Republish the live consent into the app and Settings state and return it.
    /// With no telemetry started, uploads are off.
    pub fn sync_telemetry_consent(&mut self) -> Consent {
        let consent = self
            .telemetry_handle()
            .map(|telemetry| telemetry.consent())
            .unwrap_or(Consent {
                upload: false,
                source: ConsentSource::Default,
            });
        self.apply_telemetry_consent(consent);
        consent
    }

    /// Apply a consent the caller already read (for example the value returned
    /// by a toggle or reset), keeping every surface on the same answer.
    pub fn apply_telemetry_consent(&mut self, consent: Consent) {
        self.share_telemetry = consent.upload;
        self.settings.set_telemetry_consent(Some(consent));
    }
}
