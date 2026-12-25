//! Kampagne: Schwierigkeitsstufen und die Geschichte zwischen den Kapiteln.
//!
//! Ein Vanillepudding flieht vor der Sommerhitze: durch die Küche in den
//! Kühlschrank, durch den Kühlschrank ins Gefrierfach und von dort hinauf zum
//! Dessert-Buffet, wo die anderen Desserts auf ihn warten.

use crate::sprache::t;

/// Schwierigkeit einer Partie (wird mit dem Spielstand gespeichert).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Difficulty {
    #[default]
    Easy,
    Normal,
    Hard,
}

impl Difficulty {
    pub const ALL: [Difficulty; 3] = [Difficulty::Easy, Difficulty::Normal, Difficulty::Hard];

    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Difficulty::Normal,
            2 => Difficulty::Hard,
            _ => Difficulty::Easy,
        }
    }

    pub fn as_u8(self) -> u8 {
        self as u8
    }

    pub fn name(self) -> &'static str {
        match self {
            Difficulty::Easy => t("EASY", "LEICHT"),
            Difficulty::Normal => "NORMAL",
            Difficulty::Hard => t("HARD", "SCHWER"),
        }
    }

    /// Kurzbeschreibung im Auswahlmenü (zwei Zeilen).
    pub fn info(self) -> [&'static str; 2] {
        match self {
            Difficulty::Easy => [t("PLENTY OF TIME, SLOW ENEMIES,", "VIEL ZEIT, LANGSAME GEGNER,"), t("AS MANY TRIES AS YOU LIKE", "UNENDLICH VIELE VERSUCHE")],
            Difficulty::Normal => [t("YOU MELT FASTER,", "DU SCHMILZT SCHNELLER,"), t("ENEMIES AND PLATFORMS ARE QUICKER", "GEGNER UND PLATTFORMEN SIND FLINKER")],
            Difficulty::Hard => [t("ONLY 3 LIVES PER CHAPTER, FEWER", "NUR 3 LEBEN PRO KAPITEL, WENIGER"), t("CHECKPOINTS, EVERYTHING IS FAST", "CHECKPOINTS, ALLES IST SCHNELL")],
        }
    }

    /// Sekunden, bis der Pudding ohne Abkühlung schmilzt (bzw. einfriert).
    pub fn melt_time(self) -> f32 {
        match self {
            Difficulty::Easy => 80.0,
            Difficulty::Normal => 55.0,
            Difficulty::Hard => 40.0,
        }
    }

    /// Tempo der Gegner (Donuts).
    pub fn enemy_speed(self) -> f32 {
        match self {
            Difficulty::Easy => 1.0,
            Difficulty::Normal => 1.3,
            Difficulty::Hard => 1.6,
        }
    }

    /// Tempo beweglicher Plattformen.
    pub fn platform_speed(self) -> f32 {
        match self {
            Difficulty::Easy => 1.0,
            Difficulty::Normal => 1.15,
            Difficulty::Hard => 1.3,
        }
    }

    /// Tempo der rotierenden Zuckerstangen.
    pub fn spinner_speed(self) -> f32 {
        match self {
            Difficulty::Easy => 1.0,
            Difficulty::Normal => 1.25,
            Difficulty::Hard => 1.5,
        }
    }

    /// Leben pro Kapitel (`None` = unbegrenzt).
    pub fn lives(self) -> Option<u32> {
        match self {
            Difficulty::Hard => Some(3),
            _ => None,
        }
    }

    /// Ist Checkpoint `i` von `n` aktiv? Auf „Schwer“ nur jeder zweite (der
    /// letzte bleibt immer).
    pub fn checkpoint_enabled(self, i: usize, n: usize) -> bool {
        self != Difficulty::Hard || i % 2 == 1 || i + 1 == n
    }
}

/// Eine Seite der Geschichte.
pub struct StoryCard {
    pub title: &'static str,
    pub lines: &'static [&'static str],
}

pub const STORY_LEN: usize = 9;
/// Vor jedem Kapitel eine Karte, am Ende der Abspann.
const STORY: [StoryCard; STORY_LEN] = [
    StoryCard {
        title: "KAPITEL 1: DER KÜCHENTISCH",
        lines: &[
            "SOMMER. DIE SONNE KNALLT DURCHS KÜCHENFENSTER.",
            "AUF DEM TISCH WIRD EIN KLEINER VANILLEPUDDING",
            "IMMER WEICHER UND WACKELIGER ...",
            "",
            "DER KÜHLSCHRANK STEHT GANZ HINTEN IN DER KÜCHE.",
            "ERSTMAL RUNTER VOM TISCH: AB IN DEN BROTKASTEN!",
        ],
    },
    StoryCard {
        title: "KAPITEL 2: DER HERD",
        lines: &[
            "DER BROTKASTEN FÜHRT DIREKT ZUM HERD.",
            "DIE PLATTEN GLÜHEN IM TAKT -",
            "BLOSS NICHT DRAUF STEHEN BLEIBEN!",
            "",
            "DAHINTER WARTET ENDLICH DER KÜHLSCHRANK.",
        ],
    },
    StoryCard {
        title: "KAPITEL 3: IM KÜHLSCHRANK",
        lines: &[
            "GESCHAFFT! DOCH DIE TÜR KLEMMT,",
            "UND WARME LUFT STRÖMT HEREIN.",
            "",
            "KLETTERE ÜBER GLASBÖDEN, BUTTER UND GLÄSER",
            "HINÜBER ZUR KÜHLSCHRANKTÜR!",
        ],
    },
    StoryCard {
        title: "KAPITEL 4: DIE KÜHLSCHRANKTÜR",
        lines: &[
            "IN DEN TÜRFÄCHERN STEHEN FLASCHEN, EIER",
            "UND SENFTUBEN DICHT AN DICHT.",
            "",
            "GANZ OBEN WARTET DIE KLAPPE",
            "ZUM GEFRIERFACH!",
        ],
    },
    StoryCard {
        title: "KAPITEL 5: DAS GEFRIERFACH",
        lines: &[
            "BRRR! HIER IST ES SO KALT, DASS DER PUDDING",
            "LANGSAM EINFRIERT. DAS EIS IST SPIEGELGLATT.",
            "",
            "SCHNAPP DIR WARMEN KAKAO",
            "UND KÄMPF DICH TIEFER INS EIS!",
        ],
    },
    StoryCard {
        title: "KAPITEL 6: DIE EISHÖHLE",
        lines: &[
            "HINTER DEM EIS LIEGT EINE GEHEIME HÖHLE.",
            "MANCHE EISSCHOLLEN SIND BRÜCHIG -",
            "BLEIB NICHT ZU LANGE AUF IHNEN STEHEN!",
            "",
            "EIN LÜFTUNGSSCHACHT FÜHRT NACH OBEN.",
        ],
    },
    StoryCard {
        title: "KAPITEL 7: AUF DEM KÜHLSCHRANK",
        lines: &[
            "DER SCHACHT ENDET OBEN AUF DEM KÜHLSCHRANK.",
            "HIER IST ES WIEDER WARM UND STAUBIG.",
            "",
            "ÜBER MÜSLIPACKUNGEN UND KEKSDOSEN",
            "GEHT ES ZUR GROSSEN PARTY!",
        ],
    },
    StoryCard {
        title: "KAPITEL 8: DAS DESSERT-BUFFET",
        lines: &[
            "GANZ OBEN WARTEN DIE ANDEREN DESSERTS.",
            "SIE FEIERN EINE GROSSE PARTY!",
            "",
            "ABER DER WEG ZUR TORTE IST GEFÄHRLICH:",
            "DONUTS, ZUCKERSTANGEN UND TIEFE SAHNE.",
        ],
    },
    StoryCard {
        title: "GERETTET!",
        lines: &[
            "DER KLEINE PUDDING IST IN SICHERHEIT,",
            "KÜHL, FEST UND WACKELIG WIE NIE.",
            "",
            "DIE DESSERTS FEIERN IHN ALS HELDEN.",
            "",
            "DANKE FÜRS SPIELEN!",
            "EIN SPIEL VON THEUNKN0WNC0DE",
        ],
    },
];

/// Dasselbe auf Englisch.
const STORY_EN: [StoryCard; STORY_LEN] = [
    StoryCard {
        title: "CHAPTER 1: THE KITCHEN TABLE",
        lines: &[
            "SUMMER. THE SUN BLAZES THROUGH THE WINDOW.",
            "ON THE TABLE A LITTLE VANILLA PUDDING",
            "IS GETTING SOFTER AND WOBBLIER ...",
            "",
            "THE FRIDGE IS AT THE FAR END OF THE KITCHEN.",
            "FIRST GET OFF THE TABLE: INTO THE BREAD BIN!",
        ],
    },
    StoryCard {
        title: "CHAPTER 2: THE STOVE",
        lines: &[
            "THE BREAD BIN LEADS STRAIGHT TO THE STOVE.",
            "THE PLATES GLOW TO A BEAT -",
            "WHATEVER YOU DO, DO NOT STAND STILL!",
            "",
            "BEHIND IT THE FRIDGE IS WAITING AT LAST.",
        ],
    },
    StoryCard {
        title: "CHAPTER 3: IN THE FRIDGE",
        lines: &[
            "MADE IT! BUT THE DOOR IS JAMMED,",
            "AND WARM AIR IS STREAMING IN.",
            "",
            "CLIMB OVER GLASS SHELVES, BUTTER AND JARS",
            "ACROSS TO THE FRIDGE DOOR!",
        ],
    },
    StoryCard {
        title: "CHAPTER 4: THE FRIDGE DOOR",
        lines: &[
            "THE DOOR SHELVES ARE PACKED WITH BOTTLES,",
            "EGGS AND TUBES OF MUSTARD.",
            "",
            "AT THE VERY TOP THE FLAP",
            "TO THE FREEZER IS WAITING!",
        ],
    },
    StoryCard {
        title: "CHAPTER 5: THE FREEZER",
        lines: &[
            "BRRR! IT IS SO COLD IN HERE THAT THE PUDDING",
            "SLOWLY FREEZES. THE ICE IS SMOOTH AS GLASS.",
            "",
            "GRAB SOME WARM COCOA",
            "AND FIGHT YOUR WAY DEEPER INTO THE ICE!",
        ],
    },
    StoryCard {
        title: "CHAPTER 6: THE ICE CAVE",
        lines: &[
            "BEHIND THE ICE LIES A SECRET CAVE.",
            "SOME ICE FLOES ARE BRITTLE -",
            "DO NOT STAND ON THEM FOR TOO LONG!",
            "",
            "AN AIR SHAFT LEADS UP.",
        ],
    },
    StoryCard {
        title: "CHAPTER 7: ON TOP OF THE FRIDGE",
        lines: &[
            "THE SHAFT ENDS ON TOP OF THE FRIDGE.",
            "HERE IT IS WARM AND DUSTY AGAIN.",
            "",
            "ACROSS CEREAL BOXES AND COOKIE TINS",
            "TO THE BIG PARTY!",
        ],
    },
    StoryCard {
        title: "CHAPTER 8: THE DESSERT BUFFET",
        lines: &[
            "THE OTHER DESSERTS ARE WAITING AT THE TOP.",
            "THEY ARE HAVING A BIG PARTY!",
            "",
            "BUT THE WAY TO THE CAKE IS DANGEROUS:",
            "DONUTS, CANDY CANES AND DEEP CREAM.",
        ],
    },
    StoryCard {
        title: "SAVED!",
        lines: &[
            "THE LITTLE PUDDING IS SAFE,",
            "COOL, FIRM AND WOBBLIER THAN EVER.",
            "",
            "THE DESSERTS CELEBRATE IT AS A HERO.",
            "",
            "THANK YOU FOR PLAYING!",
            "A GAME BY THEUNKN0WNC0DE",
        ],
    },
];

/// Karte `i` in der gewählten Sprache.
pub fn story(i: usize) -> &'static StoryCard {
    if crate::sprache::deutsch() { &STORY[i] } else { &STORY_EN[i] }
}

/// Ziel-Text am Kapitelanfang.
pub fn goal_text(chapter: usize) -> &'static str {
    match chapter {
        0 => t("OFF TO THE BREAD BIN!", "AB IN DEN BROTKASTEN!"),
        1 => t("OFF TO THE FRIDGE!", "AB IN DEN KÜHLSCHRANK!"),
        2 => t("ACROSS TO THE FRIDGE DOOR!", "HINÜBER ZUR KÜHLSCHRANKTÜR!"),
        3 => t("UP TO THE FREEZER!", "HOCH ZUM GEFRIERFACH!"),
        4 => t("DEEPER INTO THE ICE!", "TIEFER INS EIS!"),
        5 => t("TO THE AIR SHAFT!", "ZUM LÜFTUNGSSCHACHT!"),
        6 => t("OFF TO THE PARTY!", "AB ZUR PARTY!"),
        _ => t("OFF TO THE PARTY CAKE!", "AB ZUR PARTY-TORTE!"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::text_width;
    use alloc::vec::Vec;

    /// Jede Zeile passt in beiden Sprachen auf das 320 breite Bild, und jede
    /// Seite der Geschichte hat in beiden gleich viele Zeilen (sie erscheinen
    /// im Takt).
    #[test]
    fn texte_passen_in_beiden_sprachen() {
        for (d, e) in STORY.iter().zip(&STORY_EN) {
            assert_eq!(d.lines.len(), e.lines.len(), "{}", e.title);
            for z in d.lines.iter().chain(e.lines).chain([&d.title, &e.title]) {
                assert!(text_width(z, 1) <= 316, "{z}: {}", text_width(z, 1));
            }
        }
        let mut tipps = 0;
        let mut zu_breit = Vec::new();
        for i in 0..crate::level::LEVELS.len() {
            for z in crate::level::text(i).lines().filter(|z| z.starts_with("hint")) {
                let teile: Vec<&str> = z.split('|').collect();
                assert_eq!(teile.len(), 2, "Tipp ohne beide Sprachen: {z}");
                let de = teile[0].split_whitespace().skip(5).collect::<Vec<_>>().join(" ");
                for x in [de.as_str(), teile[1].trim()] {
                    assert!(!x.is_empty(), "{z}");
                    if text_width(x, 1) > 316 {
                        zu_breit.push(alloc::string::String::from(x));
                    }
                }
                tipps += 1;
            }
        }
        assert!(zu_breit.is_empty(), "{zu_breit:?}");
        assert!(tipps > 90, "{tipps}");
    }
}
