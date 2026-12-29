use crate::{Analysis, FACT_SCHEMA_VERSION};

use super::{AdapterError, AdapterRequest};

pub const ADAPTER_CONTRACT_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdapterContract {
    pub version: u32,
    pub fact_schema_version: u32,
}

impl AdapterContract {
    pub const CURRENT: Self = Self {
        version: ADAPTER_CONTRACT_VERSION,
        fact_schema_version: FACT_SCHEMA_VERSION,
    };
}

pub trait LanguageAdapter: Send + Sync {
    fn contract(&self) -> AdapterContract {
        AdapterContract::CURRENT
    }

    fn implementation_version(&self) -> &'static str;

    fn implementation_fingerprint(&self) -> String;

    /// Identity of any frontend selected at runtime, independent of its installed path.
    fn frontend_fingerprint(&self) -> Result<Option<String>, AdapterError> {
        Ok(None)
    }

    fn analyze(&self, request: &AdapterRequest) -> Result<Analysis, AdapterError>;

    fn analyze_with_cancel(
        &self,
        request: &AdapterRequest,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Analysis, AdapterError> {
        if cancelled() {
            return Err(AdapterError::new("adapter cancelled"));
        }
        self.analyze(request)
    }
}
