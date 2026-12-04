//! Ready-made example projects ("templates") for the welcome screen. Like a Microsoft Project
//! template (.mpt), choosing one starts a new, untitled project with the template's tasks,
//! links and people already in place. Only ordinary Project data is used (outline, durations,
//! finish-to-start links, resources), so the result saves to .mpp like any other project.

use crate::icons::Icon;
use crate::model::*;
use chrono::NaiveDate;

pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    pub blurb: &'static str,
    pub icon: Icon,
}

pub const TEMPLATES: [Template; 4] = [
    Template { id: "party", name: "Birthday party", blurb: "Guests, cake, games and the big day", icon: Icon::Sparkle },
    Template { id: "move", name: "Move house", blurb: "Pack, move and settle into a new home", icon: Icon::Folder },
    Template { id: "school", name: "School project", blurb: "Pick a topic, research, make it, present", icon: Icon::Note },
    Template { id: "website", name: "Launch a website", blurb: "Plan, write, design, build and go live", icon: Icon::Timeline },
];

/// (outline level, name, working days (0 = milestone), rows it comes after (1-based), people)
type Row = (u32, &'static str, f64, &'static [usize], &'static [&'static str]);

const PARTY: &[Row] = &[
    (1, "Plan the party", 0.0, &[], &[]),
    (2, "Pick a date and a place", 1.0, &[], &["You"]),
    (2, "Make the guest list", 1.0, &[2], &["You"]),
    (2, "Send the invitations", 1.0, &[3], &["You"]),
    (1, "Get ready", 0.0, &[], &[]),
    (2, "Buy decorations", 1.0, &[2], &["Helper"]),
    (2, "Order the cake", 1.0, &[3], &["You"]),
    (2, "Plan games and music", 2.0, &[2], &["Helper"]),
    (2, "Decorate", 1.0, &[6, 7, 8], &["You", "Helper"]),
    (1, "Party time!", 0.0, &[4, 9], &[]),
];

const MOVE: &[Row] = &[
    (1, "Before the move", 0.0, &[], &[]),
    (2, "Pick a moving day", 1.0, &[], &["You"]),
    (2, "Book a moving van", 1.0, &[2], &["You"]),
    (2, "Get boxes and tape", 1.0, &[2], &["Helper"]),
    (2, "Pack each room", 5.0, &[4], &["You", "Helper"]),
    (2, "Tell everyone the new address", 1.0, &[2], &["You"]),
    (1, "Moving day", 0.0, &[], &[]),
    (2, "Load the van", 1.0, &[3, 5], &["Movers"]),
    (2, "Drive to the new home", 1.0, &[8], &["Movers"]),
    (2, "Unload the van", 1.0, &[9], &["Movers"]),
    (1, "Settle in", 0.0, &[], &[]),
    (2, "Unpack the kitchen", 1.0, &[10], &["You"]),
    (2, "Unpack the other rooms", 3.0, &[10], &["You", "Helper"]),
    (2, "Hand back the old keys", 1.0, &[10], &["You"]),
    (2, "Moved in!", 0.0, &[12, 13, 14], &[]),
];

const SCHOOL: &[Row] = &[
    (1, "Choose a topic", 1.0, &[], &["Student"]),
    (1, "Find out about it", 3.0, &[1], &["Student"]),
    (1, "Make it", 0.0, &[], &[]),
    (2, "Write the words", 2.0, &[2], &["Student"]),
    (2, "Draw the pictures", 2.0, &[2], &["Student"]),
    (2, "Put the poster together", 1.0, &[4, 5], &["Student", "Parent"]),
    (1, "Practise saying it out loud", 1.0, &[6], &["Student"]),
    (1, "Show the class", 0.0, &[7], &[]),
];

const WEBSITE: &[Row] = &[
    (1, "Plan", 0.0, &[], &[]),
    (2, "Decide what the site is for", 1.0, &[], &["Owner"]),
    (2, "List the pages", 1.0, &[2], &["Owner"]),
    (1, "Make", 0.0, &[], &[]),
    (2, "Write the text", 4.0, &[3], &["Writer"]),
    (2, "Design the look", 5.0, &[3], &["Designer"]),
    (2, "Build the pages", 6.0, &[6], &["Developer"]),
    (2, "Add the text and pictures", 2.0, &[5, 7], &["Developer", "Writer"]),
    (1, "Launch", 0.0, &[], &[]),
    (2, "Test on phones and computers", 2.0, &[8], &["Owner", "Developer"]),
    (2, "Fix what's broken", 2.0, &[10], &["Developer"]),
    (2, "Site is live!", 0.0, &[11], &[]),
];

/// Build the template with this id, starting on `today` (or the next working day).
pub fn build(id: &str, today: NaiveDate) -> Option<Project> {
    let (name, rows) = match id {
        "party" => ("Birthday party", PARTY),
        "move" => ("Move house", MOVE),
        "school" => ("School project", SCHOOL),
        "website" => ("Launch a website", WEBSITE),
        _ => return None,
    };
    let mut p = Project::new_blank(today);
    p.name = name.into();
    // people, in the order they first appear
    let mut people: Vec<&str> = vec![];
    for (_, _, _, _, who) in rows {
        for w in who.iter() {
            if !people.contains(w) {
                people.push(w);
            }
        }
    }
    for w in &people {
        let uid = p.alloc_res_uid();
        p.resources.push(Resource::new(uid, w));
        p.ensure_resource_calendar(uid);
    }
    for (k, (lvl, task, days, _, who)) in rows.iter().enumerate() {
        let uid = p.alloc_uid();
        let dur = (*days * p.minutes_per_day as f64) as i64;
        let mut t = Task::new(uid, task, dur);
        t.level = *lvl;
        // a row with deeper rows under it is a summary task, not a milestone
        let has_children = rows.get(k + 1).is_some_and(|next| next.0 > *lvl);
        t.milestone = *days == 0.0 && !has_children;
        t.assignments = who
            .iter()
            .filter_map(|w| p.resources.iter().find(|r| r.name == *w))
            .map(|r| Assignment::new(r.uid, 1.0, dur))
            .collect();
        p.tasks.push(t);
    }
    for (i, (_, _, _, after, _)) in rows.iter().enumerate() {
        for &a in after.iter() {
            let pu = p.tasks[a - 1].uid;
            p.tasks[i].preds.push(Link { pred: pu, kind: LinkType::FS, lag: 0 });
        }
    }
    p.schedule();
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_builds_and_schedules() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        for t in TEMPLATES.iter() {
            let p = build(t.id, today).expect(t.id);
            assert!(!p.tasks.is_empty(), "{}", t.id);
            assert!(!p.cycle_warning, "{}", t.id);
            assert!(p.finish_date() > p.start_moment(), "{}", t.id);
            // summary rows aren't milestones
            assert!(p.tasks.iter().filter(|t| t.summary).all(|t| !t.milestone), "{}", t.id);
        }
    }

    #[test]
    fn templates_save_as_mpp() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 4).unwrap();
        let p = build("party", today).unwrap();
        let bytes = crate::mppbuild::build_mpp(crate::mppbuild::Template::Seed, &p).expect("mpp");
        assert!(bytes.len() > 1000);
    }
}
