//! Ingest wizard state machine (pure, UI-agnostic, no I/O).
//!
//! `Idle → CardDetected → Choosing → Album → Confirm → Copying → Done → Ejected`
//! with side states `Paused` and `Conflict` handled by the service layer.
//! The UI renders one decision per screen from the current [`WizardStep`].

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum WizardStep {
    Idle,
    /// Card scanned: "There are 34 photos on the card." (localized by the UI).
    CardDetected {
        count: usize,
        first_year: Option<i32>,
        last_year: Option<i32>,
    },
    /// "Choose your photos" — visible checkmarks + count, all / none.
    Choosing {
        total: usize,
        selected: usize,
    },
    /// "Do you want to put these photos in a map?" — map (album) tiles.
    Album {
        selected: usize,
    },
    /// "Just checking" — plain summary before copying.
    Confirm {
        selected: usize,
        album_id: Option<i64>,
        album_name: Option<String>,
        target_summary: String,
    },
    /// Copying in progress: "12 of 34 done".
    Copying {
        done: usize,
        total: usize,
    },
    /// Interrupted: card removed / drive missing / drive full / error.
    Paused {
        reason: String,
        missing_volume: Option<String>,
        message: String,
    },
    /// "Done! 34 photos have been saved."
    Done {
        copied: usize,
        skipped: usize,
        failed: usize,
        undoable: bool,
    },
    /// After safe eject: "The card is safe. You can take it out now."
    Ejected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WizardEvent {
    CardFound {
        count: usize,
        first_year: Option<i32>,
        last_year: Option<i32>,
    },
    Continue,
    SelectAll,
    SelectNone,
    Toggle(usize),
    ChooseAlbum,
    SetAlbum {
        album_id: Option<i64>,
        album_name: Option<String>,
        target_summary: String,
    },
    Back,
    Confirm,
    Progress {
        done: usize,
        total: usize,
    },
    Finished {
        copied: usize,
        skipped: usize,
        failed: usize,
    },
    Paused {
        reason: String,
        missing_volume: Option<String>,
        message: String,
    },
    Resume,
    Eject,
    Ejected,
    Dismiss,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case")]
pub enum WizardEffect {
    StartCopy,
    Eject,
    Undo,
    CloseWizard,
}

#[derive(Debug, Clone)]
pub struct Wizard {
    pub step: WizardStep,
    /// Indices (0-based positions in the card's photo list) currently selected.
    pub selected: BTreeSet<usize>,
}

impl Default for Wizard {
    fn default() -> Self {
        Self::new()
    }
}

impl Wizard {
    pub fn new() -> Self {
        Wizard {
            step: WizardStep::Idle,
            selected: BTreeSet::new(),
        }
    }

    pub fn reset(&mut self) {
        self.step = WizardStep::Idle;
        self.selected.clear();
    }

    fn choosing_step(&self, total: usize) -> WizardStep {
        WizardStep::Choosing {
            total,
            selected: self.selected.len(),
        }
    }

    /// Apply one event. Returns effects the shell must execute.
    pub fn apply(&mut self, event: WizardEvent) -> Vec<WizardEffect> {
        use WizardEvent as E;
        use WizardStep as S;
        let mut effects = Vec::new();
        match event {
            E::CardFound {
                count,
                first_year,
                last_year,
            } => {
                self.selected.clear();
                self.step = S::CardDetected {
                    count,
                    first_year,
                    last_year,
                };
            }
            E::Continue => {
                if let S::CardDetected { count, .. } = self.step {
                    self.selected = (0..count).collect(); // default: alles
                    self.step = self.choosing_step(count);
                }
            }
            E::SelectAll => {
                if let S::Choosing { total, .. } = self.step {
                    self.selected = (0..total).collect();
                    self.step = self.choosing_step(total);
                }
            }
            E::SelectNone => {
                if let S::Choosing { total, .. } = self.step {
                    self.selected.clear();
                    self.step = self.choosing_step(total);
                }
            }
            E::Toggle(i) => {
                if let S::Choosing { total, .. } = self.step {
                    if i < total {
                        if !self.selected.remove(&i) {
                            self.selected.insert(i);
                        }
                    }
                    self.step = self.choosing_step(total);
                }
            }
            E::ChooseAlbum => {
                if let S::Choosing { selected, .. } = self.step {
                    if selected > 0 {
                        self.step = S::Album { selected };
                    }
                }
            }
            E::SetAlbum {
                album_id,
                album_name,
                target_summary,
            } => {
                if let S::Album { selected } = self.step {
                    self.step = S::Confirm {
                        selected,
                        album_id,
                        album_name,
                        target_summary,
                    };
                }
            }
            E::Back => match self.step {
                S::Album { selected } => {
                    // We don't store the card total in the Album step; the chosen
                    // indices remain valid, so reconstruct a total covering them.
                    let total_guess = self
                        .selected
                        .iter()
                        .next_back()
                        .map(|m| m + 1)
                        .unwrap_or(0)
                        .max(selected)
                        .max(self.selected.len());
                    self.step = self.choosing_step(total_guess);
                }
                S::Confirm { .. } => {
                    let selected = self.selected.len();
                    self.step = S::Album { selected };
                }
                S::Paused { .. } => {
                    self.step = S::Idle;
                    self.selected.clear();
                }
                _ => {}
            },
            E::Confirm => {
                if let S::Confirm { selected, .. } = self.step {
                    self.step = S::Copying {
                        done: 0,
                        total: selected,
                    };
                    effects.push(WizardEffect::StartCopy);
                }
            }
            E::Progress { done, total } => {
                if matches!(self.step, S::Copying { .. }) {
                    self.step = S::Copying {
                        done: done.min(total),
                        total,
                    };
                }
            }
            E::Finished {
                copied,
                skipped,
                failed,
            } => {
                if matches!(self.step, S::Copying { .. } | S::Paused { .. }) {
                    self.step = S::Done {
                        copied,
                        skipped,
                        failed,
                        undoable: copied > 0,
                    };
                }
            }
            E::Paused {
                reason,
                missing_volume,
                message,
            } => {
                if matches!(self.step, S::Copying { .. }) {
                    self.step = S::Paused {
                        reason,
                        missing_volume,
                        message,
                    };
                }
            }
            E::Resume => {
                if matches!(self.step, S::Paused { .. }) {
                    let total = self.selected.len().max(1);
                    self.step = S::Copying { done: 0, total };
                    effects.push(WizardEffect::StartCopy);
                }
            }
            E::Eject => {
                if matches!(self.step, S::Done { .. }) {
                    effects.push(WizardEffect::Eject);
                }
            }
            E::Ejected => {
                if matches!(self.step, S::Done { .. }) {
                    self.step = S::Ejected;
                }
            }
            E::Dismiss => {
                self.step = S::Idle;
                self.selected.clear();
                effects.push(WizardEffect::CloseWizard);
            }
        }
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn happy_flow() {
        let mut w = Wizard::new();
        assert!(matches!(w.step, WizardStep::Idle));
        w.apply(WizardEvent::CardFound {
            count: 3,
            first_year: Some(2024),
            last_year: Some(2026),
        });
        assert!(matches!(w.step, WizardStep::CardDetected { count: 3, .. }));
        w.apply(WizardEvent::Continue);
        assert_eq!(
            w.step,
            WizardStep::Choosing {
                total: 3,
                selected: 3
            }
        );
        w.apply(WizardEvent::Toggle(1));
        assert_eq!(
            w.step,
            WizardStep::Choosing {
                total: 3,
                selected: 2
            }
        );
        assert_eq!(w.selected.iter().copied().collect::<Vec<_>>(), vec![0, 2]);
        w.apply(WizardEvent::ChooseAlbum);
        assert_eq!(w.step, WizardStep::Album { selected: 2 });
        w.apply(WizardEvent::SetAlbum {
            album_id: Some(7),
            album_name: Some("Vakantie 2026".into()),
            target_summary: "Schijf A".into(),
        });
        assert!(matches!(
            w.step,
            WizardStep::Confirm {
                selected: 2,
                album_id: Some(7),
                ..
            }
        ));
        let fx = w.apply(WizardEvent::Confirm);
        assert_eq!(fx, vec![WizardEffect::StartCopy]);
        assert_eq!(w.step, WizardStep::Copying { done: 0, total: 2 });
        w.apply(WizardEvent::Progress { done: 1, total: 2 });
        assert_eq!(w.step, WizardStep::Copying { done: 1, total: 2 });
        w.apply(WizardEvent::Finished {
            copied: 2,
            skipped: 0,
            failed: 0,
        });
        assert_eq!(
            w.step,
            WizardStep::Done {
                copied: 2,
                skipped: 0,
                failed: 0,
                undoable: true
            }
        );
        let fx = w.apply(WizardEvent::Eject);
        assert_eq!(fx, vec![WizardEffect::Eject]);
        w.apply(WizardEvent::Ejected);
        assert_eq!(w.step, WizardStep::Ejected);
        let fx = w.apply(WizardEvent::Dismiss);
        assert_eq!(fx, vec![WizardEffect::CloseWizard]);
        assert!(matches!(w.step, WizardStep::Idle));
    }

    #[test]
    fn cannot_continue_without_selection_and_back_navigation_works() {
        let mut w = Wizard::new();
        w.apply(WizardEvent::CardFound {
            count: 2,
            first_year: None,
            last_year: None,
        });
        w.apply(WizardEvent::Continue);
        w.apply(WizardEvent::SelectNone);
        assert_eq!(
            w.step,
            WizardStep::Choosing {
                total: 2,
                selected: 0
            }
        );
        w.apply(WizardEvent::ChooseAlbum);
        assert_eq!(
            w.step,
            WizardStep::Choosing {
                total: 2,
                selected: 0
            },
            "no album step without selection"
        );
        w.apply(WizardEvent::SelectAll);
        w.apply(WizardEvent::ChooseAlbum);
        w.apply(WizardEvent::Back);
        assert_eq!(w.selected.len(), 2);
        assert!(matches!(
            w.step,
            WizardStep::Choosing {
                total: 2,
                selected: 2
            }
        ));
        w.apply(WizardEvent::ChooseAlbum);
        w.apply(WizardEvent::SetAlbum {
            album_id: None,
            album_name: None,
            target_summary: "Schijf B".into(),
        });
        w.apply(WizardEvent::Back);
        assert_eq!(w.step, WizardStep::Album { selected: 2 });
    }

    #[test]
    fn paused_and_resume() {
        let mut w = Wizard::new();
        w.apply(WizardEvent::CardFound {
            count: 4,
            first_year: None,
            last_year: None,
        });
        w.apply(WizardEvent::Continue);
        w.apply(WizardEvent::ChooseAlbum);
        w.apply(WizardEvent::SetAlbum {
            album_id: None,
            album_name: None,
            target_summary: "Schijf A".into(),
        });
        w.apply(WizardEvent::Confirm);
        w.apply(WizardEvent::Progress { done: 1, total: 4 });
        w.apply(WizardEvent::Paused {
            reason: "card_removed".into(),
            missing_volume: Some("card".into()),
            message: "De kaart is eruit gehaald.".into(),
        });
        assert!(matches!(w.step, WizardStep::Paused { .. }));
        let fx = w.apply(WizardEvent::Resume);
        assert_eq!(fx, vec![WizardEffect::StartCopy]);
        assert_eq!(w.step, WizardStep::Copying { done: 0, total: 4 });
        w.apply(WizardEvent::Finished {
            copied: 4,
            skipped: 0,
            failed: 0,
        });
        assert!(matches!(w.step, WizardStep::Done { copied: 4, .. }));
    }
}
