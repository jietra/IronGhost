// src/config.rs

use std::{
    fs,
    path::Path,
    sync::Arc,
    collections::HashMap,
};
use tokio::sync::{
    Mutex,
    broadcast::Sender,
    MutexGuard
};
use serde::Deserialize;
use anyhow::bail;

use crate::core::board::{
    Board,
    BoardEvent
};
use crate::agents::{
    agent::Agent,
};
use crate::observation_tools::{
    file_reader::FileReader,
    folder_explorer::FolderExplorer,
    web_searcher::WebSearcher,
    web_searcher::BraveWebSearcher,
    web_reader::WebReader,
};
use crate::stores::{
    source_store::SourceStore,
    artifact_store::FilesystemArtifactStore,
};
use crate::llm::llm::LLM;
use crate::workers::dispatcher::Dispatcher;
use crate::llm::endpoint::LlmEndpoint;

#[derive(Debug, Deserialize)]
pub struct YamlConfig {
    #[serde(default)]
    pub mission         : MissionConfig,
    
    pub artifact_store  : ArtifactStoreConfig,
    pub source_store    : SourceStoreConfig,
    
    pub services        : HashMap<String, ServiceConfig>,

    pub observers       : ObserverConfig,

    #[serde(default)]
    pub executors       : HashMap<String, LlmEndpoint>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MissionConfig {
    #[serde(default)]
    pub assessment: AssessmentConfig,
}

#[derive(Clone, Debug, Deserialize)]
pub struct AssessmentConfig {
    #[serde(default = "default_assessment_budget")]
    pub budget: u32,
}

fn default_assessment_budget() -> u32 {
    3
}

impl Default for MissionConfig {
    fn default() -> Self {
        Self {
            assessment: AssessmentConfig::default(),
        }
    }
}

impl Default for AssessmentConfig {
    fn default() -> Self {
        Self {
            budget: default_assessment_budget(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct ArtifactStoreConfig {
    pub root: String,
}

#[derive(Debug, Deserialize)]
pub struct SourceStoreConfig {
    pub root        : String,
    pub max_size_mb : u64,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceRole {
    Agent,
    Worker,
    Sentinel,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ServiceConfig {
    pub role    : ServiceRole,
    pub endpoint: LlmEndpoint,
}

#[derive(Debug, Deserialize)]
pub struct ObserverConfig {
    pub web_search: WebSearchConfig,
}

#[derive(Debug, Deserialize)]
pub struct WebSearchConfig {
    pub provider: String,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub brave_api_url       : String,
    pub brave_api_key       : String,
}

impl Config {
    pub fn load() -> anyhow::Result<Self> {

        Ok(Self {
            brave_api_url       : std::env::var("BRAVE_API_URL")?,
            brave_api_key       : std::env::var("BRAVE_API_KEY")?,
        })
    }
}

pub struct ObserverRegistry {
    pub file_reader     : FileReader,
    pub folder_explorer : FolderExplorer,
    pub web_searcher    : Arc<dyn WebSearcher>,
    pub web_reader      : WebReader,
}

//
// =========================
// System Registry
// =========================
// bootstrap system with a system registry

pub struct SystemRegistry {
    config        : Arc<Config>,                // environment variables

    // AI agents
    agents        : HashMap<String, LlmEndpoint>,    // reasoning agents (AI)
    workers       : HashMap<String, LlmEndpoint>,    // specialized agents (AI, bounded memory)
    sentinels     : HashMap<String, LlmEndpoint>,    // sentinels (stateless)

    // Deterministical tools
    observers     : ObserverRegistry,           // passive tools: sensors, recon (deterministic)
    executors     : HashMap<String, LlmEndpoint>,    // active tools : actuators (deterministic) (only with isolated environments)

    // Stores
    artifact_store: Arc<FilesystemArtifactStore>,   // file system artifact store only for now
    source_store  : Arc<SourceStore>,

    // Assessment budget
    budget        : u32,
}

impl SystemRegistry {

    pub fn config(&self) -> &Config {self.config.as_ref()}

    pub fn from_yaml( path: impl AsRef<Path> ) -> anyhow::Result<Self> {

        let yaml    : String        = fs::read_to_string(      path    )?;
        let cfg     : YamlConfig    = serde_yaml::from_str(    &yaml   )?;
        // TODO: evaluate serde_yaml -> yaml_serde

        // config
        let config  : Arc<Config>   = Arc::new(Config::load()?);

        // artifact store
        let artifact_store: Arc<FilesystemArtifactStore> = Arc::new(
            FilesystemArtifactStore::new(cfg.artifact_store.root)
        );

        // source store
        let source_store: Arc<SourceStore> = Arc::new(
            SourceStore::new(cfg.source_store.root, cfg.source_store.max_size_mb * 1024 * 1024)?
        );

        // observers
        let web_searcher = match cfg.observers.web_search.provider.as_str() {
            "brave" => {
                Arc::new(
                    BraveWebSearcher::new(config.clone())
                )
            }
            provider => bail!("[CONFIG]: Unknown web search provider: {}", provider)
        };
        let observers: ObserverRegistry = ObserverRegistry {
            file_reader     : FileReader::new(source_store.clone()),
            folder_explorer : FolderExplorer::new(source_store.clone()),
            web_searcher    : web_searcher,
            web_reader      : WebReader::new(),
        };

        let mut agents   : HashMap<String, LlmEndpoint> = HashMap::new();
        let mut workers  : HashMap<String, LlmEndpoint> = HashMap::new();
        let mut sentinels: HashMap<String, LlmEndpoint> = HashMap::new();

        for (name, service) in cfg.services {
            match service.role {
                ServiceRole::Agent => {
                    agents.insert(
                        name,
                        service.endpoint,
                    );
                }

                ServiceRole::Worker => {
                    workers.insert(
                        name,
                        service.endpoint,
                    );
                }

                ServiceRole::Sentinel => {
                    sentinels.insert(
                        name,
                        service.endpoint,
                    );
                }
            }
}

        Ok(Self {
            config,
            agents,
            workers,
            sentinels,
            observers,
            executors   : cfg.executors,
            artifact_store,
            source_store,
            budget      : cfg.mission.assessment.budget,
        })
    }

    // workers and sentinels are resolved (they generic services)
    pub fn resolve_worker(&self, name: &str) -> Option<&LlmEndpoint> {
        self.workers.get( name )
    }

    pub fn resolve_sentinel(&self,name: &str) -> Option<&LlmEndpoint> {
        self.sentinels.get( name )
    }

    // cognitive agents are spawned and linked to a Board (they are persistent services)
    pub async fn spawn_agents(&self, board: Arc<Mutex<Board>>) {

        let tx: Sender<BoardEvent> = {
            let board_guard: MutexGuard<'_, Board> = board.lock().await;
            board_guard.tx.clone()
        };

        for (name, endpoint) in &self.agents {
            let agent: Agent = Agent::new(
                name,
                board.clone(),
                tx.subscribe(),
                LLM::new(endpoint.clone()),
            );

            agent.spawn();
        }
    }

    // other getters
    pub fn observer_registry( &self ) -> &ObserverRegistry {
        &self.observers
    }

    pub fn artifact_store( &self ) -> Arc<FilesystemArtifactStore> {
        self.artifact_store.clone()
    }

    pub fn source_store( &self ) -> Arc<SourceStore> {
        self.source_store.clone()
    }

    pub fn dispatcher( self: &Arc<Self> ) -> Dispatcher {
        Dispatcher::new(self.clone())
    }

    pub fn budget( &self ) -> u32 {
        self.budget
    }

}

