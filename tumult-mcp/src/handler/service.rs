//! The edge to the MCP SDK: each request the SDK hands over goes to the
//! method of [`TumultHandler`] that answers it, with what the request says
//! about its sender.
//!
//! One handler serves every protocol revision and both transports. The SDK
//! reads the revision of a request, checks its `_meta` and gives the result
//! the form of that revision.

use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, DiscoverResult,
    GetPromptRequestParams, GetPromptResponse, ListPromptsResult, ListResourceTemplatesResult,
    ListResourcesResult, ListToolsResult, PaginatedRequestParams, ReadResourceRequestParams,
    ReadResourceResponse, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};

use super::sender::Sender;
use super::TumultHandler;

/// How long a client may keep what the server says about itself and the list
/// of its tools, in milliseconds. Both change only with another server. The
/// SDK gives every other result a time of 0.
const KEPT_MS: u64 = 5 * 60 * 1000;

impl ServerHandler for TumultHandler {
    fn get_info(&self) -> ServerConfig {
        crate::server::server_details()
    }

    async fn discover(
        &self,
        _context: RequestContext<RoleServer>,
    ) -> Result<DiscoverResult, ErrorData> {
        let revisions = self.supported_protocol_versions().into_owned();
        Ok(DiscoverResult::from_server_info(revisions, self.get_info())
            .with_ttl_ms(KEPT_MS)
            .with_cache_scope(CacheScope::Private))
    }

    async fn list_tools(
        &self,
        params: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = self
            .handle_list_tools_request(Some(page(params, &context)), Sender::of(&context))
            .await?;
        // Private, as every result: the answer depends on the token.
        Ok(tools
            .with_ttl_ms(KEPT_MS)
            .with_cache_scope(CacheScope::Private))
    }

    async fn call_tool(
        &self,
        mut params: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        params.meta = Some(context.meta.clone());
        // A refused call is a result the caller reads, not a protocol error.
        let result = self
            .handle_call_tool_request(params, Sender::of(&context))
            .await
            .unwrap_or_else(CallToolResult::from);
        Ok(result.into())
    }

    async fn list_resources(
        &self,
        params: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        self.handle_list_resources_request(Some(page(params, &context)), Sender::of(&context))
            .await
    }

    async fn list_resource_templates(
        &self,
        params: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        self.handle_list_resource_templates_request(
            Some(page(params, &context)),
            Sender::of(&context),
        )
        .await
    }

    async fn read_resource(
        &self,
        mut params: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        params.meta = Some(context.meta.clone());
        let result = self
            .handle_read_resource_request(params, Sender::of(&context))
            .await?;
        Ok(result.into())
    }

    async fn list_prompts(
        &self,
        params: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        let prompts = self
            .handle_list_prompts_request(Some(page(params, &context)), Sender::of(&context))
            .await?;
        // The texts change only with another server.
        Ok(prompts
            .with_ttl_ms(KEPT_MS)
            .with_cache_scope(CacheScope::Private))
    }

    async fn get_prompt(
        &self,
        mut params: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        params.meta = Some(context.meta.clone());
        let prompt = self
            .handle_get_prompt_request(params, Sender::of(&context))
            .await?;
        Ok(prompt.into())
    }
}

/// The page a list request asks for. The SDK takes the `_meta` of a request
/// out of its params; the handler reads the authorization there.
fn page(
    params: Option<PaginatedRequestParams>,
    context: &RequestContext<RoleServer>,
) -> PaginatedRequestParams {
    let mut params = params.unwrap_or_default();
    params.meta = Some(context.meta.clone());
    params
}
