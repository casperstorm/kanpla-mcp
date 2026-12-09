use rmcp::{Json, tool, tool_router};
use schemars::JsonSchema;
use serde::Serialize;

use crate::kanpla::Module;
use crate::server::KanplaServer;

#[derive(Serialize, JsonSchema)]
pub struct ModuleList {
    modules: Vec<Module>,
}

#[tool_router(router = modules_router, vis = "pub(super)")]
impl KanplaServer {
    #[tool(
        description = "Lists the canteens (modules) available to the Kanpla account, with the \
                       `module_id` that `get_menu` accepts.",
        annotations(title = "List modules", read_only_hint = true)
    )]
    async fn list_modules(&self) -> Result<Json<ModuleList>, String> {
        let modules = self
            .client()?
            .modules()
            .await
            .map_err(|error| error.to_string())?;
        Ok(Json(ModuleList { modules }))
    }
}
