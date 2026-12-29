//! Hands downloads to the engine one after the other, and asks about those that are in the list already.

use adw::prelude::*;
use ldm_ipc::protocol::error_code;
use ldm_ipc::types::{AddRequest, DownloadId, IfKnown};

use crate::engine::{Engine, Problem};
use crate::window::Window;

/// Something that is about to be added.
#[derive(Clone)]
pub struct Item {
    /// For messages about it.
    pub name: String,
    pub request: AddRequest,
}

pub struct Failure {
    /// Position among the items.
    pub index: usize,
    pub name: String,
    pub message: String,
}

#[derive(Default)]
pub struct Outcome {
    /// To be shown in the list.
    pub newest: Option<DownloadId>,
    pub added: Vec<usize>,
    /// In the list already, and not wanted again.
    pub left_out: Vec<usize>,
    pub failures: Vec<Failure>,
}

/// `parent` asks the questions. `is_over` ends it early, `progress` hears how many are done.
pub async fn add_all(
    window: &Window,
    engine: &Engine,
    parent: &impl IsA<gtk::Widget>,
    items: Vec<Item>,
    progress: impl Fn(usize),
    is_over: impl Fn() -> bool,
) -> Outcome {
    let mut outcome = Outcome::default();
    let mut known = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        if is_over() {
            return outcome;
        }
        progress(index);
        let request = AddRequest { if_known: IfKnown::Refuse, ..item.request.clone() };
        match engine.add(request).await {
            Ok(info) => outcome.has_added(window, index, info.id),
            Err(Problem { code: Some(error_code::KNOWN), id, .. }) => known.push((index, item, id)),
            Err(problem) => {
                outcome.failures.push(Failure { index, name: item.name, message: problem.message });
            }
        }
    }
    if known.is_empty() || is_over() {
        return outcome;
    }
    let answer = ask_about_known(&known, parent).await;
    for (index, item, id) in known {
        match answer {
            Answer::Again => match engine.add(item.request).await {
                Ok(info) => outcome.has_added(window, index, info.id),
                Err(problem) => {
                    outcome.failures.push(Failure { index, name: item.name, message: problem.message });
                }
            },
            Answer::Show => {
                outcome.newest = outcome.newest.or(id);
                outcome.left_out.push(index);
            }
            Answer::LeaveOut => outcome.left_out.push(index),
        }
    }
    outcome
}

impl Outcome {
    fn has_added(&mut self, window: &Window, index: usize, id: DownloadId) {
        window.added(id);
        self.newest = Some(id);
        self.added.push(index);
    }
}

#[derive(Clone, Copy)]
enum Answer {
    Again,
    Show,
    LeaveOut,
}

async fn ask_about_known(
    known: &[(usize, Item, Option<DownloadId>)],
    parent: &impl IsA<gtk::Widget>,
) -> Answer {
    let (heading, body, leave_out) = match known {
        [(_, item, _)] => {
            ("Already in the List".to_owned(), format!("“{}”\nDownload it again?", item.name), "_Cancel")
        }
        _ => (
            format!("{} Are in the List Already", known.len()),
            "Download them again as well?".to_owned(),
            "_Leave Out",
        ),
    };
    let dialog = adw::AlertDialog::new(Some(&heading), Some(&body));
    dialog.add_response("leave-out", leave_out);
    if let [(_, _, Some(_))] = known {
        dialog.add_response("show", "_Show in List");
    }
    dialog.add_response("again", "_Download Again");
    dialog.set_default_response(Some("again"));
    dialog.set_close_response("leave-out");
    match dialog.choose_future(Some(parent)).await.as_str() {
        "again" => Answer::Again,
        "show" => Answer::Show,
        _ => Answer::LeaveOut,
    }
}

/// Names the downloads only if there is more than one it could be about.
pub fn describe_failures(total: usize, failures: &[Failure]) -> String {
    const SHOWN: usize = 3;
    if let ([failure], 1) = (failures, total) {
        return failure.message.clone();
    }
    let mut lines = vec![format!("{} of {total} downloads could not be added:", failures.len())];
    lines.extend(failures.iter().take(SHOWN).map(|failure| format!("{}: {}", failure.name, failure.message)));
    if failures.len() > SHOWN {
        lines.push(format!("… and {} more", failures.len() - SHOWN));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failures(count: usize) -> Vec<Failure> {
        let failure = |index| Failure {
            index,
            name: format!("gopher://a.test/{index}"),
            message: "Unsupported address".into(),
        };
        (1..=count).map(failure).collect()
    }

    #[test]
    fn a_single_failure_needs_no_link() {
        assert_eq!(describe_failures(1, &failures(1)), "Unsupported address");
    }

    #[test]
    fn several_failures_are_listed_but_not_endlessly() {
        assert_eq!(
            describe_failures(4, &failures(1)),
            "1 of 4 downloads could not be added:\ngopher://a.test/1: Unsupported address"
        );
        let text = describe_failures(9, &failures(5));
        assert_eq!(text.lines().count(), 5);
        assert!(text.ends_with("… and 2 more"));
    }
}
