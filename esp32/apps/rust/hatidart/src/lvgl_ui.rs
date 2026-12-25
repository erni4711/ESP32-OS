use esp32os_app::{App, Result, WAIT_FOREVER};
use esp32os_lvgl_remote::{DartState, Event, SharedLvgl};

use crate::game::{Action, Game};
use crate::{CANCEL, CLOSE, NEW_GAME, action, restore, save};

struct Ui<'app> {
    service: SharedLvgl<'app>,
}

impl<'app> Ui<'app> {
    fn new(app: &'app App<'_>) -> Result<Self> {
        let mut service = SharedLvgl::connect(app)?;
        service.open_dart("HATi Dart - 501")?;
        Ok(Self { service })
    }

    fn update(&mut self, game: &Game, notice: &str, warning: Option<&str>, choosing: bool) -> Result<()> {
        let state = DartState {
            scores: game.scores,
            players: game.players,
            current: game.current,
            multiplier: game.multiplier,
            dart_count: game.dart_count,
            double_out: game.double_out,
            over: game.over,
            darts: game.darts.map(|dart| dart.score),
            doubles: game.darts.map(|dart| dart.double),
            choosing,
            notice,
            warning: warning.unwrap_or(""),
        };
        self.service.update_dart(&state)
    }

    fn wait_event(&mut self) -> Result<Option<Event>> {
        self.service.wait_event(WAIT_FOREVER)
    }
}

pub fn run(app: &App<'_>, _arguments: &str) -> Result<()> {
    let (mut game, mut notice, mut can_save) = match restore(app) {
        Ok(game) => (game, "Select a multiplier, then a board number", true),
        Err(_) => {
            app.log("HATi Dart: cannot restore saved state; New game is required to replace it")?;
            (Game::default(), "Saved game could not be loaded", false)
        }
    };
    let mut warning = if can_save { None } else { Some("Save unavailable - choose New game to replace saved state") };
    let mut choosing = false;
    let mut ui = Ui::new(app)?;
    ui.update(&game, notice, warning, choosing)?;

    loop {
        let event = match ui.wait_event()? {
            Some(Event::Closed) => {
                ui.service.close()?;
                return Ok(());
            }
            Some(Event::Click(id)) => id,
            Some(Event::Touch | Event::Pointer { .. }) | None => continue,
        };
        if !choosing && event == CLOSE {
            ui.service.close()?;
            return Ok(());
        }
        let next = if choosing {
            match event {
                201..=206 => {
                    choosing = false;
                    Some(Action::NewGame((event - 200) as u8))
                }
                CANCEL => {
                    choosing = false;
                    None
                }
                _ => None,
            }
        } else if event == NEW_GAME {
            choosing = true;
            None
        } else {
            action(event)
        };
        if let Some(next) = next {
            let replacing = matches!(next, Action::NewGame(_));
            match game.apply(next) {
                Ok(message) => {
                    notice = message;
                    can_save |= replacing;
                    if can_save {
                        warning = if save(app, &game).is_ok() {
                            None
                        } else {
                            app.log("HATi Dart: autosave failed; changes remain in memory only")?;
                            Some("Autosave failed - changes are only in memory")
                        };
                    }
                }
                Err(message) => notice = message,
            }
        }
        ui.update(&game, notice, warning, choosing)?;
    }
}
