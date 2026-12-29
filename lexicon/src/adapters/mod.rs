pub mod blood;
pub mod c_family;
pub mod capabilities;
mod contract;
pub mod csharp;
mod error;
mod fingerprint;
mod frontend;
pub mod gdscript;
pub mod generic;
pub mod go;
mod host;
pub mod java;
pub mod kotlin;
pub mod lotusscript;
mod model;
pub mod python;
pub mod ruby;
pub mod rust;
pub mod typescript;

/// Java accepts canonical names. Kotlin lowercases before classification.
pub(crate) fn jvm_manifest(name: &str) -> Option<&'static str> {
    match name {
        "pom.xml" => Some("maven"),
        "build.gradle" => Some("gradle-groovy"),
        "build.gradle.kts" => Some("gradle-kotlin"),
        _ => None,
    }
}

pub use capabilities::{CapabilityLevel, VerificationCapabilities, verification_capabilities};
pub use contract::{ADAPTER_CONTRACT_VERSION, AdapterContract, LanguageAdapter};
pub use error::AdapterError;
pub use host::AdapterHost;
pub use model::{AdapterMode, AdapterRequest};
