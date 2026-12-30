use super::*;

const SPLASHES: &[&str] = &[
    "Pre-beta!",
    "As seen on TV!",
    "Awesome!",
    "100% pure!",
    "May contain nuts!",
    "Better than Prey!",
    "More polygons!",
    "Sexy!",
    "Limited edition!",
    "Flashing letters!",
    "Made by Notch!",
    "Coming soon!",
    "Best in class!",
    "When it's finished!",
    "Absolutely dragon free!",
    "Excitement!",
    "More than 5000 sold!",
    "One of a kind!",
    "700+ hits on YouTube!",
    "Indev!",
    "Spiders everywhere!",
    "Check it out!",
    "Holy cow, man!",
    "It's a game!",
    "Made in Sweden!",
    "Uses LWJGL!",
    "Reticulating splines!",
    "Minecraft!",
    "Yaaay!",
    "Alpha version!",
    "Singleplayer!",
    "Keyboard compatible!",
    "Undocumented!",
    "Ingots!",
    "Exploding creepers!",
    "That's not a moon!",
    "l33t!",
    "Create!",
    "Survive!",
    "Dungeon!",
    "Exclusive!",
    "The bee's knees!",
    "Down with O.P.P.!",
    "Closed source!",
    "Classy!",
    "Wow!",
    "Not on steam!",
    "9.95 euro!",
    "Half price!",
    "Oh man!",
    "Check it out!",
    "Awesome community!",
    "Pixels!",
    "Teetsuuuuoooo!",
    "Kaaneeeedaaaa!",
    "Now with difficulty!",
    "Enhanced!",
    "90% bug free!",
    "Pretty!",
    "12 herbs and spices!",
    "Fat free!",
    "Absolutely no memes!",
    "Free dental!",
    "Ask your doctor!",
    "Minors welcome!",
    "Cloud computing!",
    "Legal in Finland!",
    "Hard to label!",
    "Technically good!",
    "Bringing home the bacon!",
    "Indie!",
    "GOTY!",
    "Ceci n'est pas une title screen!",
    "Euclidian!",
    "Now in 3D!",
    "Inspirational!",
    "Herregud!",
    "Complex cellular automata!",
    "Yes, sir!",
    "Played by cowboys!",
    "OpenGL 1.1!",
    "Thousands of colors!",
    "Try it!",
    "Age of Wonders is better!",
    "Try the mushroom stew!",
    "Sensational!",
    "Hot tamale, hot hot tamale!",
    "Play him off, keyboard cat!",
    "Guaranteed!",
    "Macroscopic!",
    "Bring it on!",
    "Random splash!",
    "Call your mother!",
    "Monster infighting!",
    "Loved by millions!",
    "Ultimate edition!",
    "Freaky!",
    "You've got a brand new key!",
    "Water proof!",
    "Uninflammable!",
    "Whoa, dude!",
    "All inclusive!",
    "Tell your friends!",
    "NP is not in P!",
    "Notch <3 Ez!",
    "Music by C418!",
    "Multiplayer!",
];

pub(super) fn splash() -> &'static str {
    SPLASHES[now_seed() as usize % SPLASHES.len()]
}

impl State {
    fn new_world(&mut self) -> Option<Cmd> {
        self.parent = self.screen;
        self.generator = GenOptions::default();
        self.goto(Screen::Generate)
    }

    pub(super) fn menus(
        &mut self,
        f: &Frame,
        online: bool,
        player: Option<&Player>,
    ) -> Option<Cmd> {
        use Screen::*;
        let x = f.cx - 100;
        let y = f.h / 4;
        match self.screen {
            Title => {
                f.blit(&f.logo, f.cx - 128, 30, 0, 0, 256, 49);
                let a = -20f32.to_radians();
                let scale = (1.8
                    - 0.1 * (f.time.fract() as f32 * std::f32::consts::TAU).sin().abs())
                    * 100.
                    / (f.font.width(self.splash) + 32) as f32;
                let origin = vec2((f.cx + 90) as f32, 70.) + vec2(a.sin(), -a.cos()) * 8. * scale;
                f.transformed(self.splash, origin, scale, a, 0xffff00);
                f.right(
                    "Copyright Mojang Specifications. Do not distribute.",
                    f.h - 10,
                    0xffffff,
                );
                self.hud.memory(f, 0x808080);
                // Buttons draw as they hit-test, so finish the frame before dispatching a click.
                let generate = f.row(y + 48, "Generate new level...");
                let multiplayer = f.row(y + 72, "Multiplayer");
                let load = f.row(y + 96, "Load level..");
                let options = f.row(y + 132, "Options...");
                let credits = f.button(x + 201, y + 132, 20, "?", true);
                #[cfg(not(target_arch = "wasm32"))]
                let quit = f.button(x - 21, y + 132, 20, "X", true);

                if generate {
                    return self.new_world();
                }
                if multiplayer {
                    return self.server_list();
                }
                if load {
                    return self.list_files(false);
                }
                if options {
                    return self.goto(Options);
                }
                if credits {
                    return self.goto(Credits);
                }
                #[cfg(not(target_arch = "wasm32"))]
                if quit {
                    return Some(Cmd::Quit);
                }
            }
            Credits => {
                f.heading("Credits", 20);
                for (line, y) in [
                    ("GenericPnpMonitor - Base for networking", 42),
                    ("SithGames members - Betatesting and feedback", 52),
                    ("MrLordSith - Everything else (Networking", 72),
                    ("implementation into Indev)", 82),
                    ("v1.3.8", f.h - 64),
                ] {
                    f.text(line, x, y, 0xffffff);
                }
                f.block(
                    54,
                    0,
                    vec2(f.cx as f32, (f.cy + 24) as f32),
                    32.,
                    (-20. * f.time as f32).to_radians(),
                    16f32.to_radians(),
                );
                if f.row(f.h - 48, "Back") || escape() {
                    return self.goto(Title);
                }
            }
            Generate => {
                f.heading("Generate new level", 20);
                let gen = &mut self.generator;
                let mut cycle = None;
                for (i, (name, index, values)) in [
                    (
                        "Type",
                        &mut gen.kind,
                        &["Inland", "Island", "Floating", "Flat"][..],
                    ),
                    ("Shape", &mut gen.shape, &["Square", "Long", "Deep"][..]),
                    ("Size", &mut gen.size, &["Small", "Normal", "Huge"][..]),
                    (
                        "Theme",
                        &mut gen.theme,
                        &["Normal", "Hell", "Paradise", "Woods"][..],
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    if f.row(
                        y - 20 + i as i32 * 24,
                        &format!("{name}: {}", values[*index as usize]),
                    ) {
                        cycle = Some((index, values.len() as u8));
                    }
                }
                let mode = f.row(
                    y + 76,
                    if gen.survival {
                        "Gamemode: Survival"
                    } else {
                        "Gamemode: Creative"
                    },
                );
                let create = f.row(y + 108, "Create");
                let cancel = f.row(y + 132, "Cancel");

                if let Some((index, count)) = cycle {
                    *index = (*index + 1) % count;
                    return None;
                }
                if mode {
                    gen.survival = !gen.survival;
                    return None;
                }
                if create || enter() {
                    gen.seed = now_seed();
                    return Some(Cmd::Generate(*gen));
                }
                if cancel || escape() {
                    return self.goto(self.parent);
                }
            }
            Pause => {
                f.heading("Game menu", 40);
                let options = f.row(y, "Options...");
                let quit = f.row(y + 24, if online { "Disconnect" } else { "Quit game" });
                let save = f.button(x, y + 48, 200, "Save level..", !online);
                let load = f.button(x, y + 72, 200, "Load level..", !online);
                let resume = f.row(y + 120, "Back to game");

                if options {
                    return self.goto(Options);
                }
                if quit {
                    return Some(Cmd::Title);
                }
                if save {
                    return self.list_files(true);
                }
                if load {
                    return self.list_files(false);
                }
                if resume || escape() {
                    return self.goto(Play);
                }
            }
            Death(networked) => {
                f.gradient(0, 0, f.w, f.h, 0x60500000, 0xa0803030);
                f.transformed("Game over!", vec2(f.cx as f32, 60.), 2., 0., 0xffffff);
                if let Some(p) = player {
                    f.heading(&format!("Score: &e{}", p.score), 100);
                }
                if networked {
                    let revive = f.row(y + 72, "Revive");
                    let disconnect = f.row(y + 96, "Disconnect");
                    if revive {
                        return Some(Cmd::Act(Action::Respawn));
                    }
                    if disconnect {
                        return Some(Cmd::Title);
                    }
                } else {
                    let generate = f.row(y + 72, "Generate new level...");
                    let load = f.row(y + 96, "Load level..");
                    let title = f.row(y + 120, "Return to title");
                    if generate {
                        return self.new_world();
                    }
                    if load {
                        return self.list_files(false);
                    }
                    if title {
                        return Some(Cmd::Title);
                    }
                }
            }
            Loading => {
                let (title, subtitle) = self.status.split_once('\n').unwrap_or((&self.status, ""));
                f.heading(title, f.cy - 20);
                f.heading(subtitle, f.cy + 4);
                let pos = ((f.time * 65.) % 160. - 80.).abs() as i32;
                f.rect(f.cx - 50, f.cy + 16, 100, 2, 0xff808080);
                f.rect(f.cx - 50 + pos, f.cy + 16, 20, 2, 0xff80ff80);
            }
            Error => {
                f.gradient(0, 0, f.w, f.h, 0xff402020, 0xff501010);
                f.heading("Error", 90);
                let mut line = 110;
                for mut remaining in self.status.lines() {
                    while !remaining.is_empty() && line < f.h - 60 {
                        let part = f.font.fit(remaining, f.w - 20);
                        f.heading(part, line);
                        remaining = &remaining[part.len()..];
                        line += 10;
                    }
                }
                if f.row(f.h - 48, "Return to title") || enter() || escape() {
                    return Some(Cmd::Title);
                }
            }
            _ => unreachable!(),
        }
        None
    }
}
