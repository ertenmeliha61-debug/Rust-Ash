//! What the server answers to clients.

use crate::Mcp;
use crate::tool::Tool;
use ash::http::{RequestExt, RequestScope};
use ash_api::{Api, Reply};
use axum::http::request::Parts;
use rmcp::handler::server::common::reject_cursor;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    Implementation, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler};
use serde_json::{Value as Json, json};
use std::sync::Arc;

/// Answers the requests of clients. Cheap to clone, as there is a new one for each request over HTTP.
#[derive(Clone)]
pub(crate) struct Server(Arc<Inner>);
struct Inner {
    api: Api,
    tools: Vec<Tool>,
    config: ServerConfig,
    /// Who all calls are made by. `None` over HTTP, where every request says it.
    scope: Option<RequestScope>,
}
impl Server {
    pub fn new(mcp: &Mcp, scope: Option<RequestScope>) -> Self {
        let mut config = ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(&mcp.name, &mcp.version));
        config.instructions = mcp.instructions.clone();
        Server(Arc::new(Inner { api: mcp.api.clone(), tools: Tool::all(mcp), config, scope }))
    }
    /// Over HTTP, rmcp puts the parts of the request that carries a call into the extensions of the
    /// call. A request without a scope is one that nobody has signed in for.
    fn scope(&self, context: &RequestContext<RoleServer>) -> RequestScope {
        match &self.0.scope {
            Some(scope) => scope.clone(),
            None => context.extensions.get::<Parts>().map(RequestExt::scope).unwrap_or_default(),
        }
    }
}
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        self.0.config.clone()
    }
    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let tools = self.0.tools.iter().map(|tool| tool.definition.clone());
        Ok(ListToolsResult::with_all_items(tools.collect()))
    }
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let api = &self.0.api;
        let tool = self.0.tools.iter().find(|tool| tool.definition.name == request.name);
        let Some(tool) = tool else {
            let message = format!("there is no tool `{}`", request.name);
            return Err(ErrorData::invalid_params(message, None));
        };
        // Models do not get to see errors of the protocol, so everything that they can do something
        // about is a result.
        let arguments = request.arguments.unwrap_or_default();
        let result = match tool.call(api, arguments, self.scope(&context)) {
            Ok(call) => api.call(call).await.map_err(|error| tool.explain(api, &error)),
            Err(problem) => Err(problem),
        };
        let result = match result {
            Ok(Reply::Value(_)) if !tool.has_result() => {
                CallToolResult::success(vec![ContentBlock::text("Done.")])
            }
            Ok(reply) => CallToolResult::structured(shown(reply)),
            // Without `structuredContent`, which would have to match the schema of the result.
            Err(problem) => CallToolResult::error(vec![ContentBlock::text(problem)]),
        };
        Ok(result.into())
    }
}
/// What [`Tool`] describes in its schemas.
fn shown(reply: Reply) -> Json {
    match reply {
        Reply::Page(page) => {
            let mut shown = json!({"records": page.records, "more": page.more});
            // Without more records it would only lead to an empty page.
            if let Some(after) = page.after.filter(|_| page.more) {
                shown["after"] = after.into();
            }
            if let Some(count) = page.count {
                shown["count"] = count.into();
            }
            shown
        }
        Reply::Deleted(key) => json!({"destroyed": key}),
        Reply::Record(json) | Reply::Value(json) => json,
    }
}
