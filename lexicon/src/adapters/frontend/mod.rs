mod capture;
pub(super) mod process;
mod runner;

#[cfg(test)]
mod tests;

pub(crate) use runner::{FrontendRunner, ProtocolResponse};
