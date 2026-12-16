//! Global choices for new agents. Installed programs and saved choices are independent.

use crate::{agents::Engine, deps::Deps};

#[derive(Default, Debug)]
pub struct EngineSettings {
    /// None follows PATH. Explicit choices are nonempty and in Engine::ALL order.
    pub(crate) chosen: Option<Vec<Engine>>,
    /// Keep the saved preference even while the engine is disabled.
    pub(crate) preferred: Option<Engine>,
}

#[derive(PartialEq, Debug)]
pub enum Absence {
    Disabled,
    NotInPath,
}

pub fn encode(engines: &[Engine]) -> String {
    engines
        .iter()
        .map(|e| e.key())
        .collect::<Vec<_>>()
        .join(",")
}

pub fn parse(value: &str) -> Option<Vec<Engine>> {
    let engines: Vec<_> = Engine::ALL
        .into_iter()
        .filter(|e| value.split(',').any(|key| key == e.key()))
        .collect();
    (!engines.is_empty() && encode(&engines) == value).then_some(engines)
}

impl EngineSettings {
    pub fn active(&self, deps: &Deps) -> Vec<Engine> {
        self.chosen
            .clone()
            .unwrap_or_else(|| Engine::ALL.into_iter().filter(|&e| deps.has(e)).collect())
    }

    /// Effective preference. Without active engines the caller blocks opening.
    pub fn preferred(&self, deps: &Deps) -> Engine {
        let active = self.active(deps);
        self.preferred
            .filter(|e| active.contains(e))
            .or(active.first().copied())
            .unwrap_or(Engine::ALL[0])
    }

    pub fn usable(&self, deps: &Deps) -> Vec<Engine> {
        self.active(deps)
            .into_iter()
            .filter(|&e| deps.has(e))
            .collect()
    }

    /// Keep the original target for the explanation even if it cannot be selected.
    pub fn target(&self, suggested: Option<Engine>, deps: &Deps) -> Engine {
        suggested.unwrap_or_else(|| self.preferred(deps))
    }

    pub fn preselect(&self, target: Engine, deps: &Deps) -> Option<Engine> {
        let usable = self.usable(deps);
        if usable.contains(&target) {
            Some(target)
        } else {
            usable.first().copied()
        }
    }

    pub fn absence(&self, e: Engine, deps: &Deps) -> Option<Absence> {
        if self.chosen.as_ref().is_some_and(|set| !set.contains(&e)) {
            Some(Absence::Disabled)
        } else if !deps.has(e) {
            Some(Absence::NotInPath)
        } else {
            None
        }
    }

    /// Start with the current active set, including when leaving automatic mode.
    pub fn toggled(&self, e: Engine, deps: &Deps) -> Result<Vec<Engine>, &'static str> {
        let active = self.active(deps);
        let next: Vec<_> = Engine::ALL
            .into_iter()
            .filter(|x| active.contains(x) != (*x == e))
            .collect();
        if next.is_empty() {
            Err("Pelo menos um motor precisa ficar ativo.")
        } else {
            Ok(next)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Engine::{Claude, Codex};

    #[test]
    fn combinations() {
        let sets = [vec![], vec![Claude], vec![Codex], vec![Claude, Codex]];
        for installed in &sets {
            let deps = Deps {
                claude: installed.contains(&Claude),
                codex: installed.contains(&Codex),
                ..Deps::default()
            };
            for chosen in &sets {
                let active = if chosen.is_empty() { installed } else { chosen };
                let usable: Vec<_> = active
                    .iter()
                    .copied()
                    .filter(|e| installed.contains(e))
                    .collect();
                for preferred in [None, Some(Claude), Some(Codex)] {
                    let s = EngineSettings {
                        chosen: (!chosen.is_empty()).then(|| chosen.clone()),
                        preferred,
                    };
                    assert_eq!(&s.active(&deps), active);
                    assert_eq!(s.usable(&deps), usable);
                    assert_eq!(
                        s.preferred(&deps),
                        preferred
                            .filter(|e| active.contains(e))
                            .or(active.first().copied())
                            .unwrap_or(Claude)
                    );
                    assert_eq!(s.target(None, &deps), s.preferred(&deps));
                    for e in Engine::ALL {
                        assert_eq!(s.target(Some(e), &deps), e);
                        assert_eq!(
                            s.absence(e, &deps),
                            if !chosen.is_empty() && !chosen.contains(&e) {
                                Some(Absence::Disabled)
                            } else if !installed.contains(&e) {
                                Some(Absence::NotInPath)
                            } else {
                                None
                            }
                        );
                        assert_eq!(
                            s.preselect(e, &deps),
                            if usable.contains(&e) {
                                Some(e)
                            } else {
                                usable.first().copied()
                            }
                        );
                        let mut next = active.clone();
                        if next.contains(&e) {
                            next.retain(|&x| x != e);
                        } else if e == Claude {
                            next.insert(0, e);
                        } else {
                            next.push(e);
                        }
                        assert_eq!(s.toggled(e, &deps).ok(), (!next.is_empty()).then_some(next));
                    }
                }
            }
        }
    }

    #[test]
    fn canonical_values() {
        for value in ["claude", "codex", "claude,codex"] {
            assert_eq!(encode(&parse(value).unwrap()), value);
        }
        for value in [
            "",
            "codex,claude",
            "claude,claude",
            "Claude",
            "claude, codex",
            "gemini",
        ] {
            assert_eq!(parse(value), None);
        }
    }
}
