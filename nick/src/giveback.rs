//! NS-108: what goes back to the Development agent of a ticket — the last suite that failed and
//! the last round the Review rejected. The rule only: no database, no disk and no screen (they are
//! in db/givebacks.rs, app/giveback.rs and ui/giveback.rs; the text is in prompt.rs).

use std::collections::BTreeSet;

use crate::checks::{Run, RunOutcome, keyed};
use crate::docs::ReviewSummary;
use crate::snapshot::opened_after;

keyed! {
    /// How the message reached the Development agent.
    Delivery {
        /// In the prompt of a new agent.
        Opening => "opening",
        /// In the terminal of a live agent, without the Enter.
        Pasted => "pasted",
        /// As the first message of a stopped agent resumed.
        Resumed => "resumed",
    }
}

/// What an agent already received; a new one, nothing (`Received::default()`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Received {
    pub runs: BTreeSet<i64>,
    /// The `gravada_em` of the rounds: their number repeats when the `review.md` is written anew.
    pub reviews: BTreeSet<String>,
}

/// What the rule reads.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    /// The rounds of the `review.md`; `None` without the file.
    pub review: Option<&'a ReviewSummary>,
    /// The last conclusive run of the ticket (`is_conclusive`).
    pub run: Option<&'a Run>,
    pub received: &'a Received,
    /// When a Review was last asked for.
    pub requested_at: Option<&'a str>,
}

/// A rejected round to give back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Round {
    pub number: usize,
    /// Its `gravada_em`: what identifies it.
    pub at: String,
    pub severity: [i64; 3],
}

/// What waits for the Development: the suite, the round, or both; never nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub run: Option<i64>,
    pub review: Option<Round>,
    /// A Review was asked for after the round: it may be out of date.
    pub stale_review: bool,
    /// The `review.md` exists and its rounds could not be read.
    pub unreadable: bool,
}

/// Why there is nothing to give back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The last round is approved, with no failed suite after it.
    Approved,
    AlreadyDelivered,
    Nothing,
    /// The rounds could not be read, and there is no suite either.
    Unreadable,
}

/// Whether a run that ended as `outcome` says something about the code: an error is of the nick,
/// and a cancelled one says nothing.
pub fn is_conclusive(outcome: RunOutcome) -> bool {
    match outcome {
        RunOutcome::Passed | RunOutcome::Failed | RunOutcome::TimedOut => true,
        RunOutcome::Running | RunOutcome::Cancelled | RunOutcome::Error => false,
    }
}

/// What the ticket has to give back to an agent that has `input.received`.
pub fn pending(input: &Input) -> Result<Pending, Refusal> {
    // A suite the operator handed to the agent of the Review is with it (NS-109).
    let failed = input.run.filter(|run| {
        !run.by_agent && is_conclusive(run.outcome) && run.outcome != RunOutcome::Passed
    });
    let (last, unreadable) = match input.review {
        None => (None, false),
        Some(ReviewSummary::Unreadable) => (None, true),
        Some(ReviewSummary::Rounds(rounds)) => (rounds.last().map(|r| (rounds.len(), r)), false),
    };
    let approved = last.filter(|(_, round)| round.approved);
    let failed = failed
        .filter(|run| approved.is_none_or(|(_, round)| opened_after(&run.started_at, &round.at)));
    let rejected = last.filter(|(_, round)| !round.approved);
    let run = failed.filter(|run| !input.received.runs.contains(&run.id));
    let review = rejected.filter(|(_, round)| !input.received.reviews.contains(&round.at));
    if run.is_none() && review.is_none() {
        return Err(if unreadable {
            Refusal::Unreadable
        } else if failed.is_some() || rejected.is_some() {
            Refusal::AlreadyDelivered
        } else if approved.is_some() {
            Refusal::Approved
        } else {
            Refusal::Nothing
        });
    }
    let stale_review = review.is_some_and(|(_, round)| {
        input
            .requested_at
            .is_some_and(|requested| opened_after(requested, &round.at))
    });
    Ok(Pending {
        run: run.map(|run| run.id),
        review: review.map(|(number, round)| Round {
            number,
            at: round.at.clone(),
            severity: round.severity,
        }),
        stale_review,
        unreadable,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::Purpose;
    use crate::docs::ReviewRound;

    fn run(id: i64, started_at: &str, outcome: RunOutcome) -> Run {
        Run {
            id,
            ticket_id: 1,
            agent_id: None,
            purpose: Purpose::Opening,
            started_at: started_at.into(),
            duration: None,
            head: None,
            branch: None,
            tree: None,
            dirty: false,
            outcome,
            decision: None,
            stale: false,
            error: None,
            venv: None,
            by_agent: false,
        }
    }

    fn rounds(rounds: &[(&str, bool)]) -> ReviewSummary {
        ReviewSummary::Rounds(
            rounds
                .iter()
                .map(|(at, approved)| ReviewRound {
                    origins: None,
                    at: (*at).into(),
                    approved: *approved,
                    severity: [1, 2, 0],
                })
                .collect(),
        )
    }

    /// The answer as (the run, the number of the round), of an agent that received `runs` and
    /// `reviews`.
    fn given(
        review: Option<&ReviewSummary>,
        run: Option<&Run>,
        runs: &[i64],
        reviews: &[&str],
    ) -> Result<(Option<i64>, Option<usize>), Refusal> {
        let received = Received {
            runs: runs.iter().copied().collect(),
            reviews: reviews.iter().map(|at| at.to_string()).collect(),
        };
        pending(&Input {
            review,
            run,
            received: &received,
            requested_at: None,
        })
        .map(|p| (p.run, p.review.map(|round| round.number)))
    }

    const NINE: &str = "2026-12-29T09:00:00Z";
    const TEN: &str = "2026-12-29T10:00:00Z";
    const ELEVEN: &str = "2026-12-29T11:00:00Z";

    #[test]
    fn what_waits_and_what_was_already_given() {
        let failed = run(7, NINE, RunOutcome::Failed);
        let hung = run(8, NINE, RunOutcome::TimedOut);
        let rejected = rounds(&[(NINE, true), (TEN, false)]);
        for (review, run, runs, reviews, expected) in [
            (None, None, &[][..], &[][..], Err(Refusal::Nothing)),
            (None, Some(&failed), &[], &[], Ok((Some(7), None))),
            (None, Some(&hung), &[], &[], Ok((Some(8), None))),
            (Some(&rejected), None, &[], &[], Ok((None, Some(2)))),
            (
                Some(&rejected),
                Some(&failed),
                &[],
                &[],
                Ok((Some(7), Some(2))),
            ),
            // Each one already received; an old one says nothing of the last.
            (
                Some(&rejected),
                Some(&failed),
                &[7],
                &[],
                Ok((None, Some(2))),
            ),
            (
                Some(&rejected),
                Some(&failed),
                &[6],
                &[TEN],
                Ok((Some(7), None)),
            ),
            (
                Some(&rejected),
                Some(&failed),
                &[7],
                &[TEN],
                Err(Refusal::AlreadyDelivered),
            ),
            (
                Some(&rejected),
                None,
                &[],
                &[TEN],
                Err(Refusal::AlreadyDelivered),
            ),
            (Some(&rejected), None, &[], &[NINE], Ok((None, Some(2)))),
            (
                None,
                Some(&failed),
                &[7],
                &[],
                Err(Refusal::AlreadyDelivered),
            ),
        ] {
            assert_eq!(
                given(review, run, runs, reviews),
                expected,
                "{runs:?} {reviews:?}"
            );
        }
    }

    /// The approval closes what came before it: only a suite that started after it still goes.
    #[test]
    fn an_approval_closes_what_came_before_it() {
        let approved = rounds(&[(NINE, false), (TEN, true)]);
        let failed = |at: &str| run(7, at, RunOutcome::Failed);
        for (at, expected) in [
            (NINE, Err(Refusal::Approved)),
            (TEN, Err(Refusal::Approved)),
            (ELEVEN, Ok((Some(7), None))),
            // As text, "…00.5Z" < "…00Z": the instant says after.
            ("2026-12-29T10:00:00.5Z", Ok((Some(7), None))),
        ] {
            assert_eq!(
                given(Some(&approved), Some(&failed(at)), &[], &[]),
                expected,
                "{at}"
            );
        }
        let late = failed(ELEVEN);
        assert_eq!(
            given(Some(&approved), Some(&late), &[7], &[]),
            Err(Refusal::AlreadyDelivered)
        );
        assert_eq!(
            given(Some(&approved), None, &[], &[]),
            Err(Refusal::Approved)
        );
    }

    /// A suite that passed, or one handed to the agent of the Review (NS-109), gives nothing back.
    #[test]
    fn only_a_failed_suite_of_the_nick_goes_back() {
        let rejected = rounds(&[(TEN, false)]);
        let mut by_agent = run(7, ELEVEN, RunOutcome::Failed);
        by_agent.by_agent = true;
        for last in [run(7, ELEVEN, RunOutcome::Passed), by_agent] {
            assert_eq!(given(None, Some(&last), &[], &[]), Err(Refusal::Nothing));
            assert_eq!(
                given(Some(&rejected), Some(&last), &[], &[]),
                Ok((None, Some(1)))
            );
        }
        // The database never gives one of these as the last conclusive; the rule agrees.
        for outcome in [
            RunOutcome::Running,
            RunOutcome::Cancelled,
            RunOutcome::Error,
        ] {
            assert!(!is_conclusive(outcome));
            let last = run(7, ELEVEN, outcome);
            assert_eq!(given(None, Some(&last), &[], &[]), Err(Refusal::Nothing));
        }
    }

    #[test]
    fn a_review_that_cannot_be_read() {
        let unreadable = ReviewSummary::Unreadable;
        assert_eq!(
            given(Some(&unreadable), None, &[], &[]),
            Err(Refusal::Unreadable)
        );
        let failed = run(7, TEN, RunOutcome::Failed);
        assert_eq!(
            given(Some(&unreadable), Some(&failed), &[7], &[]),
            Err(Refusal::Unreadable)
        );
        let answer = pending(&Input {
            review: Some(&unreadable),
            run: Some(&failed),
            received: &Received::default(),
            requested_at: Some(ELEVEN),
        });
        assert_eq!(
            answer,
            Ok(Pending {
                run: Some(7),
                review: None,
                stale_review: false,
                unreadable: true,
            })
        );
    }

    /// A Review asked for after the round makes it stale, only while the round is what goes.
    #[test]
    fn a_round_older_than_the_last_request_is_stale() {
        let rejected = rounds(&[(TEN, false)]);
        let failed = run(7, ELEVEN, RunOutcome::Failed);
        let stale = |requested_at: Option<&str>, reviews: &[&str]| {
            let received = Received {
                runs: BTreeSet::new(),
                reviews: reviews.iter().map(|at| at.to_string()).collect(),
            };
            pending(&Input {
                review: Some(&rejected),
                run: Some(&failed),
                received: &received,
                requested_at,
            })
            .unwrap()
            .stale_review
        };
        assert!(!stale(None, &[]));
        assert!(!stale(Some(NINE), &[]));
        assert!(!stale(Some(TEN), &[]));
        assert!(stale(Some(ELEVEN), &[]));
        assert!(stale(Some("2026-12-29T10:00:00.5Z"), &[]));
        assert!(!stale(Some(ELEVEN), &[TEN]), "the round does not go");
    }
}
