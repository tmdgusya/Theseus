//! What waited for git goes on by itself once git is free or back.

use super::*;

#[test]
fn a_goal_agreed_to_while_git_is_locked_or_gone_is_written_as_soon_as_it_can_be() {
    let dir = world(&[]);
    let d = dir.path();
    let mut helm = helm(d, None, Mode::Pilot);
    assert_eq!(helm.ground(false), None);

    let lock = d.join(".git/index.lock");
    let file = std::fs::File::create(&lock).unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(60);
    file.set_modified(old).unwrap();
    assert_eq!(helm.ground(false), None, "nothing waits for it");
    let page = d.join("world/goals/pears-sorted.md");
    let set = |helm: &mut Helm, goal: &str| {
        let _ = helm.submit(&format!("/goal {goal}"));
        quiet(helm);
        news(helm).unwrap_err()
    };
    let why = set(&mut helm, "Pears sorted");
    assert!(
        why.en().contains("not in the World yet: another git"),
        "{why:?}"
    );
    assert!(
        why.en().contains("goes in as soon as that is mended"),
        "{why:?}"
    );
    let found = helm.ground(false);
    assert!(
        matches!(&found, Some(theseus_tui::Trouble::GitHeld(p)) if p.ends_with("index.lock")),
        "{found:?}"
    );
    assert!(!page.exists());
    std::fs::remove_file(&lock).unwrap();
    assert_eq!(helm.ground(false), None);
    quiet(&helm);
    assert!(
        news(&mut helm)
            .unwrap()
            .en()
            .starts_with("Your goal is set")
    );
    assert!(page.exists());

    let away = d.join("git-away");
    std::fs::rename(d.join(".git"), &away).unwrap();
    let why = set(&mut helm, "Plums sorted");
    assert!(why.en().contains("its .git folder"), "{why:?}");
    assert!(matches!(
        helm.ground(false),
        Some(theseus_tui::Trouble::GitGone(_))
    ));
    std::fs::rename(&away, d.join(".git")).unwrap();
    assert_eq!(helm.ground(false), None);
    quiet(&helm);
    assert!(
        news(&mut helm)
            .unwrap()
            .en()
            .starts_with("Your goal is set")
    );
    // nothing is left to say or to do
    assert_eq!((helm.ground(true), helm.news()), (None, vec![]));
}
