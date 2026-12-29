//! One slide of a post: its photo is taken and sent, a video is only written down.
use super::*;

/// The slide of the page, and the record it is.
pub(super) struct Shot<'a> {
    pub shortcode: &'a str,
    pub published: &'a str,
    /// Its place on the page.
    pub index: usize,
    /// Its record, that has another number when the owner changed the post.
    pub number: i64,
    pub stable_key: &'a str,
    pub item: &'a Media,
    /// How many slides the post has, if every record was seen and this is the last one.
    pub all: Option<i64>,
}
impl Shot<'_> {
    fn descriptor(&self) -> AssetDescriptor {
        AssetDescriptor {
            post_shortcode: self.shortcode.to_owned(),
            slide_index: self.number as u32,
            stable_key: self.stable_key.to_owned(),
            provider_media_id: None,
            kind: kind_of(self.item),
            declared_byte_size: None,
            declared_content_type: None,
            file_suffix: None,
            source_url_sha256: None,
            source_host: None,
            source_path: None,
            observed_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
            carousel_complete: self.all.is_some(),
            expected_assets: self.all.map(|count| count as u32),
        }
    }
}

impl Work<'_> {
    pub(super) async fn take(
        &self,
        browser: &mut Browser,
        shot: &Shot<'_>,
        taken: &mut Taken,
    ) -> Result<()> {
        let descriptor = shot.descriptor();
        if shot.item.kind == "video" {
            self.pass_video(browser, shot, &descriptor, taken).await
        } else {
            self.take_photo(browser, shot, descriptor, taken).await
        }
    }

    async fn pass_video(
        &self,
        browser: &mut Browser,
        shot: &Shot<'_>,
        descriptor: &AssetDescriptor,
        taken: &mut Taken,
    ) -> Result<()> {
        if !shot.item.next {
            revalidate(browser, shot.shortcode, shot.item).await?;
        }
        let initialized = self.initialize(descriptor, None).await?;
        if !matches!(
            initialized.disposition.as_str(),
            "video_skipped" | "already_terminal"
        ) {
            return Err(Error::new(Kind::Protocol));
        }
        taken.videos.insert(descriptor.stable_key.clone());
        let index = shot.index;
        self.pipe
            .news(
                News::Video,
                Some(index as u64),
                &format!("Slide {index}: video observed and skipped; no video bytes uploaded."),
                false,
            )
            .await
    }

    async fn take_photo(
        &self,
        browser: &mut Browser,
        shot: &Shot<'_>,
        mut descriptor: AssetDescriptor,
        taken: &mut Taken,
    ) -> Result<()> {
        let fetched = self.download(browser, shot, &descriptor).await?;
        if !shot.item.next {
            revalidate(browser, shot.shortcode, shot.item).await?;
        }
        descriptor.declared_byte_size = Some(fetched.identity.byte_size);
        descriptor.declared_content_type = Some(fetched.mime.clone());
        descriptor.file_suffix = Some(fetched.suffix.clone());
        descriptor.source_url_sha256 = Some(fetched.source_hash.clone());
        descriptor.source_host = Some(fetched.host.clone());
        descriptor.source_path = Some(fetched.source_path.clone());
        descriptor.validate().map_err(|error| {
            Error::from(error).at_local_operation(LocalOperation::OriginalValidation)
        })?;
        let receipt = media::PhotoProcessing {
            api: self.api,
            job: self.job,
            journal: self.journal,
            lease: self.lease,
            pipe: self.pipe,
            settings: self.settings,
            descriptor: &descriptor,
            fetched: &fetched,
        }
        .process()
        .await?;
        if receipt.action == ReceiptAction::Complete {
            taken.reused.insert(descriptor.stable_key);
            return Ok(());
        }
        if receipt.action != ReceiptAction::Upload {
            return Err(Error::new(Kind::Protocol));
        }
        let initialized = self.initialize(&descriptor, Some(&receipt)).await?;
        if initialized.asset_id != receipt.asset_id as i64
            || receipt.upload_id.as_ref().is_some_and(|id| {
                initialized
                    .upload_id
                    .as_ref()
                    .is_none_or(|u| u.to_string() != *id)
            })
        {
            return Err(Error::new(Kind::Protocol));
        }
        match initialized.disposition.as_str() {
            "upload_required" => {
                self.send(shot.index, &descriptor, &fetched, &initialized, taken)
                    .await
            }
            "already_staged" | "already_terminal" => {
                self.pipe
                    .show_photo(&Photo::of(&descriptor, Step::Kept))
                    .await;
                taken.reused.insert(descriptor.stable_key);
                Ok(())
            }
            _ => Err(Error::new(Kind::Protocol)),
        }
    }

    async fn download(
        &self,
        browser: &mut Browser,
        shot: &Shot<'_>,
        descriptor: &AssetDescriptor,
    ) -> Result<media::Fetched> {
        let (index, item) = (shot.index, shot.item);
        self.pipe
            .progress(crate::app::progress::Update::Phase(
                crate::app::progress::Phase::Download,
            ))
            .await?;
        self.pipe
            .event(
                &format!("Slide {index}: downloading the largest photo that is offered."),
                false,
            )
            .await?;
        let (offered, unsure) = item.offered();
        self.pipe
            .event(&format!("Slide {index}: {offered}."), unsure)
            .await?;
        self.pipe
            .show_photo(&Photo::of(descriptor, Step::Downloading).with_posted(shot.published))
            .await;
        let fetched = self
            .downloader
            .fetch(
                item.url.as_deref().ok_or_else(|| {
                    Error::new(Kind::Validation).at_local_operation(LocalOperation::PhotoDownload)
                })?,
                self.user_agent
                    .get_or_try_init(|| browser.evaluate("navigator.userAgent"))
                    .await?,
                self.staging,
                self.settings,
                self.lease,
            )
            .await?;
        self.pipe
            .event(
                &format!(
                    "Slide {index}: download complete ({} bytes).",
                    fetched.identity.byte_size
                ),
                false,
            )
            .await?;
        if let (Some(offered), Some(width)) = (item.width, width_of(&fetched.bytes))
            && width < offered
        {
            self.pipe
                .event(
                    &format!(
                        "Slide {index}: the photo is {width} wide, but {offered} was offered."
                    ),
                    true,
                )
                .await?;
        }
        let picture = small_picture(fetched.bytes.clone()).await;
        self.pipe
            .show_photo(&Photo::of(descriptor, Step::Downloading).with_picture(picture))
            .await;
        Ok(fetched)
    }

    async fn send(
        &self,
        index: usize,
        descriptor: &AssetDescriptor,
        fetched: &media::Fetched,
        initialized: &UploadInitResponse,
        taken: &mut Taken,
    ) -> Result<()> {
        self.pipe
            .progress(crate::app::progress::Update::Phase(
                crate::app::progress::Phase::Upload,
            ))
            .await?;
        let upload = initialized
            .upload_id
            .ok_or_else(|| Error::new(Kind::Protocol))?;
        if initialized.upload_url.as_deref() != Some(&format!("/api/v1/uploads/{upload}/content"))
            || initialized.max_bytes < fetched.identity.byte_size as i64
        {
            return Err(Error::new(Kind::Protocol));
        }
        let upload_body = json!({"upload_id":upload,"job_id":self.job.job_id,"run_id":self.job.run_id,"content_length":fetched.identity.byte_size,"content_type":fetched.mime,"client_sha256":fetched.identity.sha256});
        let policy = mutation(
            self.journal,
            self.job,
            self.settings,
            "upload.content",
            &upload_body,
        )
        .guarded(self.lease);
        self.pipe
            .event(
                &format!("Slide {index}: uploading original bytes to the server."),
                false,
            )
            .await?;
        self.pipe
            .show_photo(&Photo::of(descriptor, Step::Sending))
            .await;
        let ack = self
            .api
            .upload(
                &policy,
                upload,
                self.job,
                fetched.bytes.clone(),
                &fetched.mime,
                &fetched.identity,
            )
            .await?;
        if ack["sha512"] != fetched.identity.sha512 || ack["blake3"] != fetched.identity.blake3 {
            return Err(Error::new(Kind::Protocol));
        }
        fetched.verify()?;
        taken.uploaded.insert(descriptor.stable_key.clone());
        self.pipe
            .news(
                News::PhotoSent,
                Some(index as u64),
                &format!(
                    "Slide {index}: server accepted upload; archive verification remains pending."
                ),
                false,
            )
            .await?;
        self.pipe
            .show_photo(&Photo::of(descriptor, Step::Sent).with_sha256(&fetched.identity.sha256))
            .await;
        Ok(())
    }
}
