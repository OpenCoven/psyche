//! Exact upstream v1 schemas, compiled exclusively from embedded resources.
use boon::{Compiler, SchemaIndex, Schemas, UrlLoader};
use serde_json::Value;
use std::sync::OnceLock;

use super::{Error, Result};

struct Offline;

impl UrlLoader for Offline {
    fn load(&self, _: &str) -> std::result::Result<Value, Box<dyn std::error::Error>> {
        Err("unknown embedded schema".into())
    }
}

struct Profiles {
    schemas: Schemas,
    binding: SchemaIndex,
    base: SchemaIndex,
    evidence: SchemaIndex,
}

impl Profiles {
    fn load() -> Result<Self> {
        let mut compiler = Compiler::new();
        compiler.use_loader(Box::new(Offline));
        let mut schemas = Schemas::new();
        for source in [
            include_str!("schemas/base/common.schema.json"),
            include_str!("schemas/base/automation-receipt.schema.json"),
            include_str!("schemas/authority/common.schema.json"),
            include_str!("schemas/authority/automation-execution-binding.schema.json"),
            include_str!("schemas/authority/automation-receipt-authority-evidence.schema.json"),
        ] {
            let doc: Value = serde_json::from_str(source).map_err(|_| Error::Invalid)?;
            let id = doc["$id"].as_str().ok_or(Error::Invalid)?.to_owned();
            compiler
                .add_resource(&id, doc)
                .map_err(|_| Error::Invalid)?;
        }
        let mut compile = |suffix: &str| {
            compiler
                .compile(
                    &format!("https://opencoven.ai/spec/coven-automations/{suffix}.schema.json"),
                    &mut schemas,
                )
                .map_err(|_| Error::Invalid)
        };
        let binding = compile("authority/v1/automation-execution-binding")?;
        let base = compile("v1/automation-receipt")?;
        let evidence = compile("authority/v1/automation-receipt-authority-evidence")?;
        Ok(Self {
            schemas,
            binding,
            base,
            evidence,
        })
    }
}

fn profiles() -> Result<&'static Profiles> {
    static PROFILES: OnceLock<Result<Profiles>> = OnceLock::new();
    PROFILES
        .get_or_init(Profiles::load)
        .as_ref()
        .map_err(|_| Error::Invalid)
}

pub(super) fn binding(value: &Value) -> Result<()> {
    let p = profiles()?;
    p.schemas
        .validate(value, p.binding)
        .map_err(|_| Error::Invalid)
}

pub(super) fn receipt(base: &Value, evidence: &Value) -> Result<()> {
    let p = profiles()?;
    p.schemas
        .validate(base, p.base)
        .map_err(|_| Error::Invalid)?;
    p.schemas
        .validate(evidence, p.evidence)
        .map_err(|_| Error::Invalid)
}
