//! The edge to the MCP SDK: each request the SDK hands over goes to the
//! method of [`TumultHandler`] that answers it, with what the request says
//! about its sender.
//!
//! One handler serves every protocol revision and both transports. The SDK
//! reads the revision of a request, checks its `_meta` and gives the result
//! the form of that revision.

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ListResourcesResult, ListToolsResult,
    PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};

use super::sender::Sender;
use super::TumultHandler;

impl ServerHandler for TumultHandler {
    fn get_info(&self) -> ServerConfig {
        crate::server::server_details()
    }

    async fn list_tools(
        &self,
        params: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        self.handle_list_tools_request(Some(page(params, &context)), Sender::of(&context))
            .await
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
