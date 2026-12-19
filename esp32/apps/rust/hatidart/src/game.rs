pub const STATE_SIZE: usize = 28;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dart {
    pub score: u8,
    pub double: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub scores: [u16; 6],
    pub players: u8,
    pub current: u8,
    pub multiplier: u8,
    pub darts: [Dart; 3],
    pub dart_count: u8,
    pub double_out: bool,
    pub over: bool,
}

pub enum Action {
    Multiplier(u8),
    Hit(u8),
    Submit,
    Correct,
    Miss,
    DoubleOut,
    NewGame(u8),
}

impl Default for Game {
    fn default() -> Self {
        Self {
            scores: [501; 6],
            players: 1,
            current: 0,
            multiplier: 1,
            darts: [Dart::default(); 3],
            dart_count: 0,
            double_out: true,
            over: false,
        }
    }
}

impl Game {
    pub fn apply(&mut self, action: Action) -> Result<&'static str, &'static str> {
        if let Action::NewGame(players) = action {
            if !(1..=6).contains(&players) {
                return Err("Choose between 1 and 6 players");
            }
            *self = Self { players, multiplier: 0, ..Self::default() };
            return Ok("New game - select x1, x2 or x3");
        }
        if let Action::DoubleOut = action {
            self.double_out = !self.double_out;
            return Ok(if self.double_out { "Double out enabled" } else { "Straight out enabled" });
        }
        if self.over {
            return Err("Game over - choose New game");
        }
        match action {
            Action::Multiplier(value) => {
                if !(1..=3).contains(&value) {
                    return Err("Select x1, x2 or x3");
                }
                self.multiplier = value;
                Ok("Select a number on the board")
            }
            Action::Hit(value) => {
                if self.dart_count == 3 {
                    return Err("Three darts entered - submit or correct");
                }
                if self.multiplier == 0 {
                    return Err("Select x1, x2 or x3 first");
                }
                if !(1..=20).contains(&value) && value != 25 {
                    return Err("Choose a board number or bull");
                }
                if value == 25 && self.multiplier == 3 {
                    return Err("Bull only supports x1 or x2");
                }
                self.darts[self.dart_count as usize] =
                    Dart { score: value * self.multiplier, double: self.multiplier == 2 };
                self.dart_count += 1;
                self.multiplier = 1;
                Ok("Dart entered - x1 selected for next dart")
            }
            Action::Correct => {
                if self.dart_count == 0 {
                    return Err("No dart to correct");
                }
                self.dart_count -= 1;
                self.darts[self.dart_count as usize] = Dart::default();
                Ok("Last dart removed")
            }
            Action::Submit => {
                if self.dart_count == 0 {
                    return Err("Enter at least one dart first");
                }
                let score = self.scores[self.current as usize];
                let total: u16 = self.darts.iter().map(|dart| u16::from(dart.score)).sum();
                let final_double = self.darts[self.dart_count as usize - 1].double;
                let bust =
                    total > score || (self.double_out && (score - total == 1 || (score == total && !final_double)));
                if !bust {
                    self.scores[self.current as usize] -= total;
                    self.over = self.scores[self.current as usize] == 0;
                }
                self.clear_visit();
                if !self.over {
                    self.next_player();
                }
                Ok(if bust {
                    "Bust - visit not counted"
                } else if self.over {
                    "Checkout! Choose New game to play again"
                } else {
                    "Visit counted"
                })
            }
            Action::Miss => {
                self.clear_visit();
                self.multiplier = 1;
                self.next_player();
                Ok("Fail - 0 points; visit ended")
            }
            Action::DoubleOut | Action::NewGame(_) => unreachable!(),
        }
    }

    fn clear_visit(&mut self) {
        self.dart_count = 0;
        self.darts.fill(Dart::default());
    }

    fn next_player(&mut self) {
        self.current = (self.current + 1) % self.players;
    }

    pub fn encode(&self) -> [u8; STATE_SIZE] {
        let mut bytes = [0; STATE_SIZE];
        bytes[..4].copy_from_slice(b"HDT1");
        bytes[4..10].copy_from_slice(&[
            self.players,
            self.current,
            self.multiplier,
            self.dart_count,
            u8::from(self.double_out),
            u8::from(self.over),
        ]);
        for (index, score) in self.scores.iter().enumerate() {
            bytes[10 + index * 2..12 + index * 2].copy_from_slice(&score.to_le_bytes());
        }
        for (index, dart) in self.darts.iter().enumerate() {
            bytes[22 + index * 2] = dart.score;
            bytes[23 + index * 2] = u8::from(dart.double);
        }
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != STATE_SIZE || &bytes[..4] != b"HDT1" || bytes[8] > 1 || bytes[9] > 1 {
            return None;
        }
        let mut game = Self {
            players: bytes[4],
            current: bytes[5],
            multiplier: bytes[6],
            dart_count: bytes[7],
            double_out: bytes[8] == 1,
            over: bytes[9] == 1,
            ..Self::default()
        };
        if !(1..=6).contains(&game.players)
            || game.current >= game.players
            || game.multiplier > 3
            || game.dart_count > 3
        {
            return None;
        }
        for (index, score) in game.scores.iter_mut().enumerate() {
            *score = u16::from_le_bytes([bytes[10 + index * 2], bytes[11 + index * 2]]);
            if *score > 501
                || (index >= game.players as usize && *score != 501)
                || (*score == 0 && (!game.over || index != game.current as usize))
            {
                return None;
            }
        }
        if game.over && (game.scores[game.current as usize] != 0 || game.dart_count != 0) {
            return None;
        }
        for (index, dart) in game.darts.iter_mut().enumerate() {
            let score = bytes[22 + index * 2];
            let double = bytes[23 + index * 2];
            if double > 1 {
                return None;
            }
            if index >= game.dart_count as usize {
                if score != 0 || double != 0 {
                    return None;
                }
            } else if double == 1 {
                if !((2..=40).contains(&score) && score % 2 == 0 || score == 50) {
                    return None;
                }
            } else if !((1..=20).contains(&score) || score == 25 || (score <= 60 && score > 0 && score % 3 == 0)) {
                return None;
            }
            *dart = Dart { score, double: double == 1 };
        }
        Some(game)
    }
}
