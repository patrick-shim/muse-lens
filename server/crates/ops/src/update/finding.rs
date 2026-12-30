//! Finds a newer release and brings it here, whole and checked.
use super::*;

impl Updater<'_> {
    /// The published release, signed with a known key, when something is left to do with it: its
    /// server is newer, or the apps do not have theirs.
    pub(super) async fn look(
        &self,
        memory: &mut Memory,
    ) -> std::result::Result<Option<Candidate>, UpdateProblem> {
        let published = self.releases.latest().await?;
        memory.checked_at = Some(Utc::now());
        memory.forget_passing_problem();
        let Some(published) = published else {
            if memory.looked_at.take().is_some() {
                tracing::warn!(
                    event = "release_missing",
                    "GitHub names no complete release"
                );
                memory
                    .save(&self.updates())
                    .map_err(|_| UpdateProblem::NotFitting)?;
            }
            return Ok(None);
        };
        let manifest = Manifest::open(&published.manifest, &published.signature, &self.keys)
            .map_err(|error| {
                tracing::error!(event="release_refused",detail=%error,"The published release was refused");
                UpdateProblem::NotGenuine
            })?;
        let server = manifest.server();
        let present = memory.installed.build;
        // GitHub may still name the release before for a minute after a new one was published.
        if memory.looked_at.replace(manifest.number()) != Some(manifest.number()) {
            tracing::info!(
                event = "release_named",
                build = manifest.number(),
                running = present,
                "GitHub names another release than before"
            );
            memory
                .save(&self.updates())
                .map_err(|_| UpdateProblem::NotFitting)?;
        }
        let stock = memory.apps.is_none_or(|apps| apps < manifest.build);
        // An app goes only with a server that is at least the one it was published with.
        if server.build < present || (server.build == present && !stock) {
            return Ok(None);
        }
        memory.coming = stock.then(|| ComingApp {
            version: manifest.version.clone(),
            build: manifest.build,
        });
        let folder = self
            .updates()
            .join("inbox")
            .join(manifest.number().to_string());
        let keep = || -> std::io::Result<()> {
            fs::create_dir_all(&folder)?;
            fs::write(folder.join(MANIFEST_FILE), &published.manifest)?;
            fs::write(folder.join(SIGNATURE_FILE), &published.signature)
        };
        keep().map_err(|_| UpdateProblem::NotFitting)?;
        Ok(Some(Candidate {
            manifest,
            folder,
            server: (server.build > present).then_some(server),
            stock,
        }))
    }

    /// Every file of the release that is needed, each checked, and the server's part unpacked.
    pub(super) async fn bring(
        &self,
        memory: &Memory,
        candidate: &Candidate,
    ) -> std::result::Result<(), UpdateProblem> {
        let manifest = &candidate.manifest;
        let Some(package) = manifest.package(Target::Server) else {
            return Err(UpdateProblem::NotFitting);
        };
        let next = candidate.server.as_ref();
        let missing: Vec<_> = manifest
            .packages
            .iter()
            .filter(|package| match Target::named(&package.target) {
                Some(Target::Server) => next.is_some(),
                known => candidate.stock && known.is_some(),
            })
            .filter(|package| {
                package
                    .verify(&candidate.folder.join(&package.file))
                    .is_err()
            })
            .collect();
        for package in missing {
            tracing::info!(
                event = "release_fetched",
                build = manifest.number(),
                bytes = package.bytes,
                "A file of the release is being fetched"
            );
            self.tell(memory, UpdateState::Fetching, next)
                .map_err(|_| UpdateProblem::NotFitting)?;
            let path = candidate.folder.join(&package.file);
            let partial = candidate.folder.join(format!("{}.partial", package.file));
            self.releases.fetch(package, &partial).await?;
            if let Err(error) = package.verify(&partial) {
                tracing::error!(event="package_refused",detail=%error,"A package of the release was refused");
                let _ = fs::remove_file(&partial);
                return Err(UpdateProblem::NotGenuine);
            }
            fs::rename(partial, path).map_err(|_| UpdateProblem::NotFitting)?;
        }
        let release = next.map(|server| self.release(server.build));
        if let Some(release) = release.filter(|release| !release.is_dir()) {
            unpack(&candidate.folder.join(&package.file), &release).map_err(|error| {
                tracing::error!(event="package_not_unpacked",detail=%error,"The server package could not be unpacked");
                UpdateProblem::NotFitting
            })?;
        }
        Ok(())
    }
}
