use std::sync::Arc;

use crate::guest::apps::{
    Act, App, Apps, Family, Found, Icon, Job, Package, Plan, Problem, Status, mock::Mock,
};
use crate::guest::shell::Stop;
use crate::words::{Text, Words};

use super::{Applications, Connection, apps};

impl Applications for Apps<'_> {
    fn family(&self) -> Family {
        self.family()
    }
    fn installed(&self, lang: &str) -> Result<Vec<App>, Problem> {
        self.installed(lang)
    }
    fn icon(&self, hash: &str) -> Option<Arc<Icon>> {
        self.icon(hash)
    }
    fn shelf(&self) -> Result<Vec<apps::Choice>, Problem> {
        self.shelf()
    }
    fn find(&self, text: &str) -> Result<Vec<Found>, Problem> {
        self.find(text)
    }
    fn updates(&self, now: u64, force: bool) -> Result<Vec<Package>, Problem> {
        self.updates(now, force)
    }
    fn plan(&self, act: &Act, start: std::time::Instant) -> Result<Plan, Problem> {
        self.review_since(act, start)
    }
    fn apply(&mut self, plan: &Plan, now: u64) -> Result<Option<Job>, Problem> {
        Apps::apply(self, plan, now).map(Some)
    }
    fn status(&self, job: &Job) -> Result<Status, Problem> {
        self.status(job)
    }
    fn follow(
        &self,
        job: &Job,
        stop: &Stop,
        tracker: &apps::install::Tracker,
    ) -> Result<(), Problem> {
        self.observe(job, stop, tracker)
    }

    fn open_registered(
        &mut self,
        link: &Connection,
        id: &str,
        words: Words,
    ) -> Result<Option<apps::Window>, Problem> {
        let local = link.local_access()?.ok_or(Problem::Invalid)?;
        Apps::open_registered(
            self,
            local.access.as_ref(),
            &local.display,
            id,
            words.lang.tag(),
        )
        .map(Some)
    }

    fn direct(
        &mut self,
        link: &Connection,
        act: &Act,
        words: Words,
    ) -> Result<Option<apps::Window>, Problem> {
        match act {
            Act::Launch(id) => {
                let local = link.local_access()?.ok_or(Problem::Invalid)?;
                return self
                    .launch(
                        local.access.as_ref(),
                        &local.display,
                        id,
                        words.lang.tag(),
                        None,
                    )
                    .map(Some);
            }
            Act::Close(id) => self.close(id, &mut |_| false)?,
            Act::Launcher { id, put } => {
                let row = self
                    .installed(words.lang.tag())?
                    .into_iter()
                    .find(|a| a.id == *id)
                    .ok_or(Problem::Missing)?;
                self.launcher(&row, *put)?;
            }
            _ => return Err(Problem::Invalid),
        }
        Ok(None)
    }
}

impl Applications for Mock {
    fn family(&self) -> Family {
        self.family
    }
    fn installed(&self, _: &str) -> Result<Vec<App>, Problem> {
        self.installed()
    }
    fn icon(&self, _: &str) -> Option<Arc<Icon>> {
        None
    }
    fn shelf(&self) -> Result<Vec<apps::Choice>, Problem> {
        apps::shelf()
    }
    fn find(&self, text: &str) -> Result<Vec<Found>, Problem> {
        self.find(text)
    }
    fn updates(&self, _: u64, _: bool) -> Result<Vec<Package>, Problem> {
        self.updates()
    }
    fn plan(&self, act: &Act, _: std::time::Instant) -> Result<Plan, Problem> {
        self.plan(act)
    }
    fn apply(&mut self, plan: &Plan, now: u64) -> Result<Option<Job>, Problem> {
        self.now = now;
        self.apply(plan)?;
        Ok(None)
    }
    fn status(&self, _: &Job) -> Result<Status, Problem> {
        Ok(Status::Finished)
    }
    fn follow(&self, _: &Job, _: &Stop, _: &apps::install::Tracker) -> Result<(), Problem> {
        Ok(())
    }

    fn open_registered(
        &mut self,
        link: &Connection,
        id: &str,
        words: Words,
    ) -> Result<Option<apps::Window>, Problem> {
        if !self
            .installed()?
            .iter()
            .any(|app| app.id == id && app.in_launcher)
        {
            return Err(Problem::Missing);
        }
        self.direct(link, &Act::Launch(id.into()), words)
    }

    fn direct(
        &mut self,
        _: &Connection,
        act: &Act,
        _: Words,
    ) -> Result<Option<apps::Window>, Problem> {
        self.apply(&self.plan(act)?)?;
        Ok(None)
    }
}

#[derive(Clone)]
pub(super) struct Activity {
    job: Job,
    pub label: Text,
}

impl Activity {
    pub fn from_problem(problem: Problem) -> Result<Self, Problem> {
        match problem {
            Problem::Loading(job) => Ok(Self {
                job,
                label: "apps_loading",
            }),
            Problem::Working(job) => Ok(Self {
                job,
                label: "apps_working",
            }),
            other => Err(other),
        }
    }

    pub fn running(&self, link: &Connection, words: Words) -> Result<bool, Problem> {
        let job = self.job.clone();
        match link.programs(words, false, move |apps| apps.status(&job))? {
            Status::Running => Ok(true),
            Status::Finished | Status::Changed => Ok(false),
            Status::Interrupted => Err(Problem::RepairNeeded),
            Status::Failed(lines) => Err(Problem::Program(lines)),
        }
    }
}
