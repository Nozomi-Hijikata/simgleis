use clap::ValueEnum;

#[derive(Clone, Copy, ValueEnum)]
pub enum Guide {
    Start,
    Observe,
    Verify,
    Recover,
}

impl Guide {
    pub fn all() -> impl Iterator<Item = Self> {
        Self::value_variants().iter().copied()
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Observe => "observe",
            Self::Verify => "verify",
            Self::Recover => "recover",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Start => include_str!("../../../docs/guides/start.md"),
            Self::Observe => include_str!("../../../docs/guides/observe.md"),
            Self::Verify => include_str!("../../../docs/guides/verify.md"),
            Self::Recover => include_str!("../../../docs/guides/recover.md"),
        }
    }

    pub fn title(self) -> &'static str {
        self.text().lines().next().unwrap().trim_start_matches("# ")
    }
}

pub fn show(topic: Option<Guide>) {
    if let Some(guide) = topic {
        print!("{}", guide.text());
    } else {
        for guide in Guide::all() {
            println!("simgleis guide {:8}  {}", guide.name(), guide.title());
        }
    }
}
