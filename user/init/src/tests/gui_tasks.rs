//! Spravce uloh v relaci (sada `gui`): skutecny kanal taskd relace
//! (`tasks::client_session`, jako pri spusteni z listy), aplikace teze
//! relace v prehledu a jeji ukonceni tlacitkem Zrusit v radku ulohy.
//! Pripad, ktery hlasil uzivatel: Zrusit u aplikaci relace nesel.

use alloc::string::String;
use alloc::vec::Vec;
use core::time::Duration;

use guiproto::a11y::{Role, actions, state};
use guiproto::control::InspectRequest;
use libos::initfs::Initfs;
use libos::job::Job;
use libos::spawn::StartHandle;
use libos::{Startup, time};

use super::gui::{ask, wait_tree, wait_window, with};
use super::{TestResult, fail};
use crate::{check, tasks};

/// Testovaci relace (neni v seznamu relaci initu).
const SESSION: u64 = 0x7a5_0091;
const TIMEOUT: Duration = Duration::from_secs(30);

pub fn task_manager_cancels_session_app(startup: &Startup) -> TestResult {
    // Aplikace relace: `echo` ve vlastnim jobu (bezi, dokud je kanal otevreny).
    let fs = Initfs::open(startup).map_err(|e| fail("initfs", e))?;
    let image = fs.find("echo").ok_or("echo neni v initfs")?;
    let parent = libos::job::current().map_err(|e| fail("vlastni job", e))?;
    let job = Job::create(&parent).map_err(|e| fail("JOB_CREATE", e))?;
    let (proc_app, ch) = libos::spawn_in(&job, "ulohy-gui", image, Vec::new()).map_err(|e| fail("spusteni", e))?;
    tasks::app("ulohy-gui", "org.test.ulohy-gui", &job, SESSION, tasks::AppKind::App);
    let r = with(|s| {
        let before = s.gui.apps.len();
        let r = (|| -> TestResult {
            let client = tasks::client_session(SESSION).map_err(|e| fail("kanal Spravce uloh relace", e))?;
            s.gui.launch_extra(startup, "gui-tasks", alloc::vec![StartHandle::user(client.into_handle())]).map_err(|e| fail("spusteni gui-tasks", e))?;
            let w = wait_window(&s.inspect, "org.magnumopus.tasks")?;
            // V testu neni kolo supervisoru: odpovedi taskd producentovi
            // relace zpracuje `tasks_apps::poll` pri kazdem dotazu.
            let pump = || crate::tasks_apps::poll();
            let name = "Zrušit: Aplikace ulohy-gui";
            let t = wait_tree(&s.inspect, w.id, "aplikace relace se Zrusit", |t| {
                pump();
                t.iter().any(|n| n.role == Role::Button && n.name == name && n.state & state::DISABLED == 0)
            })?;
            // Systemova uloha (sluzba) v teze aplikaci Zrusit nema.
            if let Some(b) = t.iter().find(|n| n.role == Role::Button && n.name.starts_with("Zrušit: ") && n.name.contains("Scrub")) {
                check!(b.state & state::DISABLED != 0, "Zrusit systemove ulohy aktivni");
            }
            let b = t.iter().find(|n| n.role == Role::Button && n.name == name).ok_or("tlacitko Zrusit chybi")?;
            ask(&s.inspect, InspectRequest::Act { window: w.id, node: b.id, action: actions::ACTIVATE, value: String::new() })?;
            let end = time::deadline_after(TIMEOUT);
            while proc_app.wait_exit(Some(0)).is_err() {
                pump();
                check!(time::now() < end, "aplikace relace po Zrusit nebezi dal");
                time::sleep(Duration::from_millis(50));
            }
            wait_tree(&s.inspect, w.id, "uloha zrusena", |t| {
                pump();
                !t.iter().any(|n| n.role == Role::Button && n.name == name && n.state & state::DISABLED == 0)
            })?;
            Ok(())
        })();
        for a in s.gui.apps.drain(before..) {
            let _ = a.process.kill();
            let _ = a.process.wait_exit(Some(time::deadline_after(Duration::from_secs(5))));
        }
        r
    });
    drop(ch);
    let _ = job.kill(0);
    crate::tasks_apps::session_closed(SESSION);
    r
}
