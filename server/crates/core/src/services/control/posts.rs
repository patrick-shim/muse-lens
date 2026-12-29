//! The posts of a profile and the photos that come with them.
use super::{MutationReply, ReplayResponse};
use crate::Result;
use crate::contracts::discovery::{
    DiscoveryRequest, DiscoveryResponse, PostDeferRequest, PostDeferResponse,
    PostInspectionRequest, PostInspectionResponse, PostResumeRequest, PostResumeResponse,
    PostSealRequest, PostSealResponse, PostSkipRequest, PostSkipResponse,
};
use crate::contracts::media::{UploadContentResponse, UploadInitRequest, UploadInitResponse};
use crate::photos::media::{AssetDescriptor, AssetReceiptSnapshot, ByteIdentity, ProcessingReport};
use crate::photos::processing::LeaseContext;
use async_trait::async_trait;
use uuid::Uuid;

#[async_trait]
pub trait Discovery: Send + Sync {
    async fn discover_posts(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        request: &DiscoveryRequest,
    ) -> Result<MutationReply<DiscoveryResponse>>;
}
#[async_trait]
pub trait Posts: Send + Sync {
    async fn skip_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostSkipRequest,
    ) -> Result<MutationReply<PostSkipResponse>>;
    async fn inspect_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostInspectionRequest,
    ) -> Result<MutationReply<PostInspectionResponse>>;
    async fn resume_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostResumeRequest,
    ) -> Result<MutationReply<PostResumeResponse>>;
    async fn seal_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostSealRequest,
    ) -> Result<MutationReply<PostSealResponse>>;
    async fn defer_post(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        shortcode: &str,
        request: &PostDeferRequest,
    ) -> Result<MutationReply<PostDeferResponse>>;
}
pub struct UploadContentRequest {
    pub upload_id: Uuid,
    pub job_id: Uuid,
    pub run_id: Uuid,
    pub agent_id: Uuid,
    pub lease_token: String,
    pub fence_generation: i64,
    pub request_id: Uuid,
    pub content_length: i64,
    pub content_type: String,
    pub client_sha256: String,
}
pub enum UploadReservation {
    Replayed(ReplayResponse),
    Pending {
        upload_id: Uuid,
        staging_object_key: String,
        declared_byte_size: i64,
    },
}
#[async_trait]
pub trait Uploads: Send + Sync {
    async fn initialize_upload(
        &self,
        job_id: Uuid,
        agent_id: Uuid,
        request_id: Uuid,
        request: &UploadInitRequest,
        maximum_bytes: i64,
    ) -> Result<MutationReply<UploadInitResponse>>;
    async fn reserve_content(&self, request: &UploadContentRequest) -> Result<UploadReservation>;
    async fn commit_staged(
        &self,
        request: &UploadContentRequest,
        identity: &ByteIdentity,
    ) -> Result<MutationReply<UploadContentResponse>>;
}
#[async_trait]
pub trait AnalysisReceipts: Send + Sync {
    async fn preflight(
        &self,
        context: &LeaseContext,
        request_id: Uuid,
        descriptor: &AssetDescriptor,
        identity: &ByteIdentity,
    ) -> Result<MutationReply<AssetReceiptSnapshot>>;
    async fn submit_analysis(
        &self,
        context: &LeaseContext,
        request_id: Uuid,
        asset_id: i64,
        receipt_id: Uuid,
        report: &ProcessingReport,
    ) -> Result<MutationReply<AssetReceiptSnapshot>>;
    async fn status(
        &self,
        agent_id: Uuid,
        job_id: Uuid,
        receipt_id: Uuid,
    ) -> Result<AssetReceiptSnapshot>;
}
