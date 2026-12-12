//! Local match ownership and transitions, independent of the window loop.
use dual_sim::{
    AiController, AiDifficulty, ArenaKind, FrameSnapshot, PlayerInput, Side, Simulation,
    SimulationConfig,
};

pub(super) const MATCH_SEED: u64 = 0x4455_414c;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GameMode {
    Demo,
    VersusAi,
    LocalTwoPlayer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ModeChoice {
    Demo,
    Basic,
    Standard,
    Advanced,
    Local,
}

impl ModeChoice {
    pub(super) const fn mode(self) -> GameMode {
        match self {
            Self::Demo => GameMode::Demo,
            Self::Basic | Self::Standard | Self::Advanced => GameMode::VersusAi,
            Self::Local => GameMode::LocalTwoPlayer,
        }
    }

    const fn difficulty(self) -> AiDifficulty {
        match self {
            Self::Basic => AiDifficulty::Basic,
            Self::Advanced => AiDifficulty::Advanced,
            _ => AiDifficulty::Standard,
        }
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Demo => "DEMO",
            Self::Basic => "AI: BASIC",
            Self::Standard => "AI: STANDARD",
            Self::Advanced => "AI: ADVANCED",
            Self::Local => "LOCAL TWO PLAYER",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MatchSelection {
    pub(super) choice: ModeChoice,
    pub(super) arena: ArenaKind,
}

impl Default for MatchSelection {
    fn default() -> Self {
        Self {
            choice: ModeChoice::Demo,
            arena: ArenaKind::Open,
        }
    }
}

impl MatchSelection {
    pub(super) fn toggle_arena(&mut self) {
        self.arena = match self.arena {
            ArenaKind::Open => ArenaKind::CentralCover,
            ArenaKind::CentralCover => ArenaKind::Open,
        };
    }
}

/// Owns both the simulation and its AI input producers; only this module replaces a match.
pub(super) struct LocalMatch {
    selection: MatchSelection,
    simulation: Simulation,
    ai: [Option<AiController>; 2],
}

impl LocalMatch {
    pub(super) fn new(selection: MatchSelection) -> Self {
        Self::with_seed(selection, MATCH_SEED)
    }

    fn with_seed(selection: MatchSelection, seed: u64) -> Self {
        let simulation = Simulation::new(
            SimulationConfig {
                arena: selection.arena,
                ..SimulationConfig::default()
            },
            seed,
        );
        let ai = create_ai_pair(selection.choice.mode(), selection.choice.difficulty(), seed);
        Self {
            selection,
            simulation,
            ai,
        }
    }

    pub(super) fn selection(&self) -> MatchSelection {
        self.selection
    }

    pub(super) fn simulation(&self) -> &Simulation {
        &self.simulation
    }

    pub(super) fn start(&mut self, selection: MatchSelection) {
        *self = Self::new(selection);
    }

    /// R retains score for a round restart/advance, but clears score for a completed match.
    pub(super) fn restart_or_advance(&mut self) {
        if self.simulation.score().is_complete() {
            self.start(self.selection);
        } else {
            self.simulation.reset_round();
        }
    }

    /// Preserve reproducibility without replaying the exact same demo forever.
    pub(super) fn restart_demo(&mut self) {
        debug_assert_eq!(self.selection.choice.mode(), GameMode::Demo);
        *self = Self::with_seed(self.selection, self.simulation.seed().wrapping_add(1));
    }

    pub(super) fn step(&mut self, local_inputs: impl FnOnce(&FrameSnapshot) -> [PlayerInput; 2]) {
        if self.simulation.round_result().is_some() {
            return;
        }
        let snapshot = self.simulation.snapshot();
        let mut inputs = local_inputs(&snapshot);
        for (input, controller) in inputs.iter_mut().zip(&mut self.ai) {
            if let Some(controller) = controller {
                *input = controller.next_input(&snapshot);
            }
        }
        self.simulation.step(inputs);
    }
}

pub(super) fn create_ai_pair(
    mode: GameMode,
    difficulty: AiDifficulty,
    seed: u64,
) -> [Option<AiController>; 2] {
    match mode {
        GameMode::Demo => [
            Some(AiController::new(Side::One, difficulty, seed)),
            Some(AiController::new(Side::Two, difficulty, seed)),
        ],
        GameMode::VersusAi => [None, Some(AiController::new(Side::Two, difficulty, seed))],
        GameMode::LocalTwoPlayer => [None, None],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_selection_replaces_simulation_and_input_ownership() {
        let mut session = LocalMatch::new(MatchSelection::default());
        session.step(|_| [PlayerInput::empty(); 2]);
        assert_eq!(session.simulation().frame(), 1);
        let selection = MatchSelection {
            choice: ModeChoice::Advanced,
            arena: ArenaKind::CentralCover,
        };
        session.start(selection);
        assert_eq!(session.selection(), selection);
        assert_eq!(session.simulation().config().arena, ArenaKind::CentralCover);
        assert_eq!(session.simulation().frame(), 0);
        assert!(session.ai[0].is_none());
        assert_eq!(
            session.ai[1].as_ref().unwrap().difficulty(),
            AiDifficulty::Advanced
        );
        session.start(MatchSelection {
            choice: ModeChoice::Local,
            ..selection
        });
        assert!(session.ai.iter().all(Option::is_none));
    }

    #[test]
    fn demo_owns_both_inputs_and_uses_reproducible_successive_seeds() {
        let mut a = LocalMatch::new(MatchSelection::default());
        let mut b = LocalMatch::new(MatchSelection::default());
        for _ in 0..2 {
            for _ in 0..30 {
                a.step(|_| [PlayerInput::empty(); 2]);
                b.step(|_| {
                    [PlayerInput {
                        right: true,
                        shortbow: true,
                        ..PlayerInput::empty()
                    }; 2]
                });
            }
            assert_eq!(a.simulation().snapshot(), b.simulation().snapshot());
            let seed = a.simulation().seed();
            a.restart_demo();
            b.restart_demo();
            assert_eq!(a.simulation().seed(), seed.wrapping_add(1));
            assert_eq!(a.simulation().frame(), 0);
        }
    }

    #[test]
    fn all_ai_difficulties_complete_matches_in_both_arenas() {
        // A deterministic controller supplies the local side as a scripted test player.
        // The actual VersusAi session still owns only side two.
        const ROUND_FRAME_LIMIT: u64 = 60 * 180;
        for choice in [
            ModeChoice::Basic,
            ModeChoice::Standard,
            ModeChoice::Advanced,
        ] {
            for arena in [ArenaKind::Open, ArenaKind::CentralCover] {
                let selection = MatchSelection { choice, arena };
                let mut session = LocalMatch::new(selection);
                let mut scripted_player =
                    AiController::new(Side::One, AiDifficulty::Advanced, MATCH_SEED);
                assert!(session.ai[0].is_none());
                assert_eq!(
                    session.ai[1].as_ref().unwrap().difficulty(),
                    choice.difficulty()
                );
                for round in 1..=5 {
                    while session.simulation().round_result().is_none()
                        && session.simulation().frame() < ROUND_FRAME_LIMIT
                    {
                        session.step(|snapshot| {
                            [scripted_player.next_input(snapshot), PlayerInput::empty()]
                        });
                    }
                    let result = session.simulation().round_result().unwrap_or_else(|| {
                        panic!("round did not finish: {choice:?} {arena:?} round {round}")
                    });
                    let score = session.simulation().score();
                    assert_eq!(result.round_number(), round);
                    assert_eq!(score.player_one_wins + score.player_two_wins, round);
                    assert_eq!(result.match_complete(), score.is_complete());
                    let terminal = session.simulation().snapshot();
                    session.step(|_| panic!("finished round sampled local input"));
                    assert_eq!(session.simulation().snapshot(), terminal);
                    println!(
                        "{choice:?} {arena:?} round {round}: {}:{} frames={} complete={}",
                        score.player_one_wins,
                        score.player_two_wins,
                        terminal.frame,
                        result.match_complete()
                    );
                    session.restart_or_advance();
                    assert!(session.simulation().round_result().is_none());
                    assert_eq!(session.simulation().frame(), 0);
                    if result.match_complete() {
                        assert_eq!(session.simulation().score().player_one_wins, 0);
                        assert_eq!(session.simulation().score().player_two_wins, 0);
                        break;
                    }
                    assert_eq!(session.simulation().score(), score);
                    assert!(
                        round < 5,
                        "first-to-three match must be complete by round five"
                    );
                }
            }
        }
    }

    #[test]
    fn local_round_flow_retains_score_then_clears_completed_match() {
        let selection = MatchSelection {
            choice: ModeChoice::Local,
            arena: ArenaKind::Open,
        };
        let mut session = LocalMatch::new(selection);
        let held = PlayerInput {
            longbow: true,
            aim_angle: Some(-std::f32::consts::FRAC_PI_2),
            ..PlayerInput::empty()
        };
        for round in 1..=3 {
            for _ in 0..dual_sim::LONGBOW_CHARGE_FRAMES {
                session.step(|_| [held, PlayerInput::empty()]);
            }
            for _ in 0..60 {
                session.step(|_| [PlayerInput::empty(); 2]);
                if session.simulation().round_result().is_some() {
                    break;
                }
            }
            let result = session
                .simulation()
                .round_result()
                .expect("round completed");
            assert_eq!(result.round_number(), round);
            assert_eq!(session.simulation().score().player_one_wins, round);
            let terminal = session.simulation().snapshot();
            session.step(|_| panic!("terminal rounds must not sample inputs"));
            assert_eq!(session.simulation().snapshot(), terminal);
            session.restart_or_advance();
            assert_eq!(
                session.simulation().score().player_one_wins,
                if round == 3 { 0 } else { round }
            );
            assert_eq!(session.simulation().frame(), 0);
            assert!(session.simulation().round_result().is_none());
        }
    }
}
