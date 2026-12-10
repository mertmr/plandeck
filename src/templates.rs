//! Ready-made example projects for the welcome screen.

use crate::icons::Icon;
use crate::model::*;
use chrono::NaiveDate;

type Row = (u32, &'static str, f64, &'static [usize], &'static [&'static str]);

pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    pub blurb: &'static str,
    pub icon: Icon,
    rows: &'static [Row],
}

pub const TEMPLATES: [Template; 4] = [
    Template {
        id: "party", name: "Birthday party", blurb: "Guests, cake, games and the big day", icon: Icon::Sparkle,
        rows: &[
            (1, "Plan the party", 0.0, &[], &[]), (2, "Pick a date and a place", 1.0, &[], &["You"]),
            (2, "Make the guest list", 1.0, &[2], &["You"]), (2, "Send the invitations", 1.0, &[3], &["You"]),
            (1, "Get ready", 0.0, &[], &[]), (2, "Buy decorations", 1.0, &[2], &["Helper"]),
            (2, "Order the cake", 1.0, &[3], &["You"]), (2, "Plan games and music", 2.0, &[2], &["Helper"]),
            (2, "Decorate", 1.0, &[6, 7, 8], &["You", "Helper"]), (1, "Party time!", 0.0, &[4, 9], &[]),
        ],
    },
    Template {
        id: "move", name: "Move house", blurb: "Pack, move and settle into a new home", icon: Icon::Folder,
        rows: &[
            (1, "Before the move", 0.0, &[], &[]), (2, "Pick a moving day", 1.0, &[], &["You"]),
            (2, "Book a moving van", 1.0, &[2], &["You"]), (2, "Get boxes and tape", 1.0, &[2], &["Helper"]),
            (2, "Pack each room", 5.0, &[4], &["You", "Helper"]), (2, "Tell everyone the new address", 1.0, &[2], &["You"]),
            (1, "Moving day", 0.0, &[], &[]), (2, "Load the van", 1.0, &[3, 5], &["Movers"]),
            (2, "Drive to the new home", 1.0, &[8], &["Movers"]), (2, "Unload the van", 1.0, &[9], &["Movers"]),
            (1, "Settle in", 0.0, &[], &[]), (2, "Unpack the kitchen", 1.0, &[10], &["You"]),
            (2, "Unpack the other rooms", 3.0, &[10], &["You", "Helper"]),
            (2, "Hand back the old keys", 1.0, &[10], &["You"]), (2, "Moved in!", 0.0, &[12, 13, 14], &[]),
        ],
    },
    Template {
        id: "school", name: "School project", blurb: "Pick a topic, research, make it, present", icon: Icon::Note,
        rows: &[
            (1, "Choose a topic", 1.0, &[], &["Student"]), (1, "Find out about it", 3.0, &[1], &["Student"]),
            (1, "Make it", 0.0, &[], &[]), (2, "Write the words", 2.0, &[2], &["Student"]),
            (2, "Draw the pictures", 2.0, &[2], &["Student"]), (2, "Put the poster together", 1.0, &[4, 5], &["Student", "Parent"]),
            (1, "Practise saying it out loud", 1.0, &[6], &["Student"]), (1, "Show the class", 0.0, &[7], &[]),
        ],
    },
    Template {
        id: "website", name: "Launch a website", blurb: "Plan, write, design, build and go live", icon: Icon::Timeline,
        rows: &[
            (1, "Plan", 0.0, &[], &[]), (2, "Decide what the site is for", 1.0, &[], &["Owner"]),
            (2, "List the pages", 1.0, &[2], &["Owner"]), (1, "Make", 0.0, &[], &[]),
            (2, "Write the text", 4.0, &[3], &["Writer"]), (2, "Design the look", 5.0, &[3], &["Designer"]),
            (2, "Build the pages", 6.0, &[6], &["Developer"]), (2, "Add the text and pictures", 2.0, &[5, 7], &["Developer", "Writer"]),
            (1, "Launch", 0.0, &[], &[]), (2, "Test on phones and computers", 2.0, &[8], &["Owner", "Developer"]),
            (2, "Fix what's broken", 2.0, &[10], &["Developer"]), (2, "Site is live!", 0.0, &[11], &[]),
        ],
    },
];

pub fn build(id: &str, today: NaiveDate) -> Option<Project> {
    let tpl = TEMPLATES.iter().find(|t| t.id == id)?;
    let mut p = Project::new_blank(today);
    p.name = tpl.name.into();
    for &(_, _, _, _, who) in tpl.rows {
        for &w in who {
            if !p.resources.iter().any(|r| r.name == w) {
                let uid = p.alloc_res_uid();
                p.resources.push(Resource::new(uid, w));
                p.ensure_resource_calendar(uid);
            }
        }
    }
    for (k, &(level, name, days, _, who)) in tpl.rows.iter().enumerate() {
        let (uid, dur) = (p.alloc_uid(), (days * p.minutes_per_day as f64) as i64);
        let milestone = days == 0.0 && !tpl.rows.get(k + 1).is_some_and(|next| next.0 > level);
        let assignments = who.iter().filter_map(|w| p.resources.iter().find(|r| r.name == *w)).map(|r| Assignment::new(r.uid, 1.0, dur)).collect();
        p.tasks.push(Task { level, milestone, assignments, ..Task::new(uid, name, dur) });
    }
    for (i, &(_, _, _, after, _)) in tpl.rows.iter().enumerate() {
        for &a in after {
            let pred = p.tasks[a - 1].uid;
            p.tasks[i].preds.push(Link { pred, kind: LinkType::FS, lag: 0 });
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
        for t in &TEMPLATES {
            let p = build(t.id, today).expect(t.id);
            assert!(!p.tasks.is_empty() && !p.cycle_warning && p.finish_date() > p.start_moment(), "{}", t.id);
            assert!(p.tasks.iter().filter(|t| t.summary).all(|t| !t.milestone), "{}", t.id);
        }
    }
}
