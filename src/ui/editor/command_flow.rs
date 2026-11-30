// The sequence of a locknote-cli request in an open session (docs/SPEC.md
// §10f "Application open"), apart from the window so it is tested with a
// recording fake. `command_ops.rs` gives the window's steps.
//
//   available? -> rules -> question -> available? -> rules again -> value ->
//   add -> save
//
// Nothing changes before the Yes, the value is drawn only after it, and a
// lock, a close or a change of the vault during the question is seen.

use crate::features::cli::protocol::{Answer, Request, Status};
use crate::features::cli::Source;
use crate::features::i18n::get;
use crate::ui::command_server::answer;
use zeroize::Zeroizing;

pub(super) trait CommandSteps {
    /// `Some(answer)` when no request can be handled now (locked, busy).
    fn unavailable(&self) -> Option<Answer>;
    /// The rules on the vault as it is now: the trimmed name and the
    /// category as the note spells it.
    fn check(&self, request: &Request) -> Result<(String, String), Answer>;
    /// The calling program, for the question (indicative).
    fn program(&self) -> String;
    /// Ask; true for Yes.
    fn confirm(&mut self, name: &str, category: &str, program: &str) -> bool;
    /// A value from the note's generator.
    fn generate(&self, name: &str, category: &str) -> Result<Zeroizing<String>, Answer>;
    /// Add the secret as Add does (dated, shown, note marked modified).
    fn add(&mut self, name: &str, category: &str, value: &str);
    /// Save the note; the failure's text.
    fn save(&mut self) -> Result<(), String>;
}

pub(super) fn run_command<S: CommandSteps>(steps: &mut S, request: &Request) -> Answer {
    if let Some(a) = steps.unavailable() {
        return a;
    }
    let (name, category) = match steps.check(request) {
        Ok(c) => c,
        Err(a) => return a,
    };
    let program = steps.program();
    let yes = steps.confirm(&name, &category, &program);
    // A lock or a close during the question wins over the answer.
    if let Some(a) = steps.unavailable() {
        return a;
    }
    if !yes {
        return answer(Status::Cancelled, get("cli.answer.cancelled"));
    }
    // The vault may have changed during the question.
    let (name, category) = match steps.check(request) {
        Ok(c) => c,
        Err(a) => return a,
    };
    let value = match request.source {
        Source::Generate => match steps.generate(&name, &category) {
            Ok(v) => v,
            Err(a) => return a,
        },
        Source::Stdin => Zeroizing::new(request.value.to_string()),
    };
    steps.add(&name, &category, &value);
    drop(value);
    match steps.save() {
        Ok(()) => answer(Status::Ok, get("cli.answer.ok").replace("{name}", &name).replace("{category}", &category)),
        Err(reason) => answer(Status::Failed, get("cli.answer.save_failed").replace("{reason}", &reason)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// What the sequence did, and what each step answers.
    #[derive(Default)]
    struct Fake {
        log: Vec<String>,
        /// Answers of `unavailable`, in turn (then `None`).
        unavailable: Vec<Option<Status>>,
        /// Answers of `check`, in turn (then Ok).
        check: Vec<Result<(), Status>>,
        yes: bool,
        save_fails: bool,
        added: Option<(String, String, String)>,
    }

    impl Fake {
        fn calls(&self, step: &str) -> usize {
            self.log.iter().filter(|l| l.as_str() == step).count()
        }
    }

    /// The steps take `&self` where the window's do: the fake is behind a
    /// `RefCell` so every call is recorded.
    struct Steps(RefCell<Fake>);

    impl CommandSteps for Steps {
        fn unavailable(&self) -> Option<Answer> {
            let mut f = self.0.borrow_mut();
            let n = f.calls("unavailable");
            f.log.push("unavailable".into());
            f.unavailable.get(n).copied().flatten().map(|s| answer(s, "u"))
        }
        fn check(&self, _r: &Request) -> Result<(String, String), Answer> {
            let mut f = self.0.borrow_mut();
            let n = f.calls("check");
            f.log.push("check".into());
            match f.check.get(n) {
                Some(Err(s)) => Err(answer(*s, "c")),
                _ => Ok(("k".into(), "General".into())),
            }
        }
        fn program(&self) -> String {
            "powershell.exe (PID 1)".into()
        }
        fn confirm(&mut self, name: &str, category: &str, program: &str) -> bool {
            let mut f = self.0.borrow_mut();
            f.log.push(format!("confirm {name} {category} {program}"));
            f.yes
        }
        fn generate(&self, _n: &str, _c: &str) -> Result<Zeroizing<String>, Answer> {
            self.0.borrow_mut().log.push("generate".into());
            Ok(Zeroizing::new("generated".into()))
        }
        fn add(&mut self, name: &str, category: &str, value: &str) {
            let mut f = self.0.borrow_mut();
            f.log.push("add".into());
            f.added = Some((name.into(), category.into(), value.into()));
        }
        fn save(&mut self) -> Result<(), String> {
            let mut f = self.0.borrow_mut();
            f.log.push("save".into());
            if f.save_fails {
                Err("disk full".into())
            } else {
                Ok(())
            }
        }
    }

    fn request(source: Source) -> Request {
        Request {
            name: " k ".into(),
            category: "general".into(),
            source,
            client: "t".into(),
            value: Zeroizing::new(if source == Source::Stdin { "given".into() } else { String::new() }),
        }
    }

    fn run(fake: Fake, source: Source) -> (Answer, Fake) {
        let mut steps = Steps(RefCell::new(fake));
        let a = run_command(&mut steps, &request(source));
        (a, steps.0.into_inner())
    }

    const CONFIRM: &str = "confirm k General powershell.exe (PID 1)";

    #[test]
    fn yes_adds_then_saves_in_order() {
        let (a, f) = run(Fake { yes: true, ..Default::default() }, Source::Stdin);
        assert_eq!(a.status, Status::Ok);
        assert_eq!(f.log, ["unavailable", "check", CONFIRM, "unavailable", "check", "add", "save"]);
        assert_eq!(f.added, Some(("k".into(), "General".into(), "given".into())));
    }

    #[test]
    fn the_value_is_generated_only_after_yes() {
        let (a, f) = run(Fake { yes: true, ..Default::default() }, Source::Generate);
        assert_eq!(a.status, Status::Ok);
        assert_eq!(f.log, ["unavailable", "check", CONFIRM, "unavailable", "check", "generate", "add", "save"]);
        assert_eq!(f.added.unwrap().2, "generated");
        let (_, f) = run(Fake { yes: false, ..Default::default() }, Source::Generate);
        assert_eq!(f.calls("generate"), 0, "No: nothing drawn");
    }

    #[test]
    fn locked_or_busy_asks_nothing() {
        for status in [Status::Locked, Status::Busy] {
            let (a, f) = run(Fake { unavailable: vec![Some(status)], yes: true, ..Default::default() }, Source::Stdin);
            assert_eq!(a.status, status);
            assert_eq!(f.log, ["unavailable"], "{status:?}");
        }
    }

    #[test]
    fn a_refused_request_asks_nothing() {
        let (a, f) = run(Fake { check: vec![Err(Status::Duplicate)], yes: true, ..Default::default() }, Source::Stdin);
        assert_eq!(a.status, Status::Duplicate);
        assert_eq!(f.log, ["unavailable", "check"]);
    }

    #[test]
    fn no_changes_nothing() {
        let (a, f) = run(Fake { yes: false, ..Default::default() }, Source::Stdin);
        assert_eq!(a.status, Status::Cancelled);
        assert_eq!(f.log, ["unavailable", "check", CONFIRM, "unavailable"]);
        assert!(f.added.is_none());
    }

    /// A lock (or a close) during the question wins over Yes and over No.
    #[test]
    fn a_lock_during_the_question_wins() {
        for yes in [true, false] {
            let (a, f) = run(Fake { unavailable: vec![None, Some(Status::Locked)], yes, ..Default::default() }, Source::Stdin);
            assert_eq!(a.status, Status::Locked, "yes={yes}");
            assert_eq!(f.log, ["unavailable", "check", CONFIRM, "unavailable"]);
            assert!(f.added.is_none());
        }
    }

    /// A secret of that name added during the question: refused after Yes.
    #[test]
    fn the_rules_are_checked_again_after_yes() {
        let (a, f) = run(Fake { check: vec![Ok(()), Err(Status::Duplicate)], yes: true, ..Default::default() }, Source::Stdin);
        assert_eq!(a.status, Status::Duplicate);
        assert_eq!(f.log, ["unavailable", "check", CONFIRM, "unavailable", "check"]);
        assert!(f.added.is_none());
    }

    #[test]
    fn a_failed_save_says_the_secret_was_added() {
        let _g = crate::features::i18n::test_support::lang_guard();
        crate::features::i18n::set_language(crate::features::i18n::Language::English);
        let (a, f) = run(Fake { yes: true, save_fails: true, ..Default::default() }, Source::Stdin);
        assert_eq!(a.status, Status::Failed);
        assert!(a.message.contains("added") && a.message.contains("disk full"), "{}", a.message);
        assert_eq!(f.log.last().map(String::as_str), Some("save"));
    }
}
