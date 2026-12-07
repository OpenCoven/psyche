//! Experimental orchestration role definition (#127, M1).
//!
//! An orchestration role is a versioned, closed definition of a position in a
//! task graph. It says what an assignee consumes, the most authority it may
//! ever receive, which runtime behaviors it needs, what evidence it owes, which
//! roles it depends on or must be separated from, how many assignees it takes
//! and what happens when its outcome is unknown. It never says who performs it
//! or how a runtime is launched.
//!
//! A definition is pinned by the SHA-256 of its RFC 8785 bytes. It is profile
//! vocabulary, not a durable record: it has no record ID, and the store never
//! holds it. Decoding a definition grants nothing. The grant ceiling is an
//! upper bound that a separate admission step intersects with Coven's signed
//! definition grant, the delegation scope, the Threads decision and any
//! familiar `ROLE.md` restriction. See `docs/PROTOCOL-OWNERSHIP.md`.

use serde::{Deserialize, Serialize};

use crate::contracts::build_receipt::deserialize_object;
use crate::contracts::strict_json;
use crate::digest::Sha256Digest;

/// The only schema version this build accepts.
pub const SCHEMA_VERSION: &str = "psyche.experimental.orchestration_role.v1";
/// Largest accepted document, in bytes.
pub const MAX_DOCUMENT_BYTES: usize = 64 * 1024;
/// Longest role key, in bytes.
pub const MAX_KEY_BYTES: usize = 64;
/// Longest purpose, in bytes.
pub const MAX_PURPOSE_BYTES: usize = 512;
/// Longest capability token, in bytes.
pub const MAX_CAPABILITY_BYTES: usize = 128;
/// Most capability tokens in one ceiling.
pub const MAX_CAPABILITIES: usize = 32;
/// Most role references in `depends_on` or `separated_from`.
pub const MAX_ROLE_REFERENCES: usize = 16;
/// Most assignees one role may take.
pub const MAX_CARDINALITY: u8 = 16;

/// Structured denial for a role definition. Nothing is ever defaulted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RoleError {
    /// The document exceeds [`MAX_DOCUMENT_BYTES`].
    #[error("role definition too large")]
    TooLarge,
    /// The document names a schema version this build does not accept.
    #[error("unsupported role definition version")]
    UnsupportedVersion,
    /// The bytes are not one strict JSON object of the closed v1 shape: bad
    /// JSON, a duplicate key, an unknown or missing field, a wrong type, a
    /// positional array, or a value outside a closed vocabulary.
    #[error("malformed role definition")]
    Shape,
    /// A field breaks a v1 rule.
    #[error("invalid role definition field {field}")]
    Invalid {
        /// The dotted field path.
        field: &'static str,
    },
    /// The document decodes but is not its own canonical encoding.
    #[error("role definition is not canonical")]
    NonCanonical,
    /// Canonical encoding failed.
    #[error("role definition could not be canonicalized")]
    Canonicalization,
}

macro_rules! closed_vocabulary {
    (
        $(#[$meta:meta])* pub enum $name:ident, $what:literal {
            $($(#[$variant_meta:meta])* $variant:ident => $wire:literal),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "&'static str")]
        pub enum $name {
            $($(#[$variant_meta])* $variant),+
        }

        impl $name {
            /// Every value, in declaration order.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The wire spelling.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $wire),+
                }
            }
        }

        impl TryFrom<String> for $name {
            type Error = &'static str;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                match value.as_str() {
                    $($wire => Ok($name::$variant),)+
                    _ => Err(concat!("unknown ", $what)),
                }
            }
        }

        impl From<$name> for &'static str {
            fn from(value: $name) -> Self {
                value.as_str()
            }
        }
    };
}

closed_vocabulary! {
    /// What the ceiling lets an assignee touch beyond its bounded interface.
    pub enum ScopePolicy, "scope policy" {
        /// No external scope. The two-lane verifier.
        None => "none",
        /// Read only the exact signed input of the attempt. The two-lane digest worker.
        SignedInputRead => "signed_input_read",
    }
}

closed_vocabulary! {
    /// A runtime behavior an assignee's runtime must declare. This mirrors the
    /// coven-runtimes `Capabilities` flags, which that repository owns. A
    /// behavior is a precondition for assignment and grants nothing.
    pub enum RuntimeBehavior, "runtime behavior" {
        /// Long-lived stream-json process.
        Stream => "stream",
        /// The caller can pre-assign the session ID at launch.
        PreassignedSessionId => "preassigned_session_id",
        /// Extended-thinking toggle.
        Think => "think",
        /// Speed selection.
        Speed => "speed",
    }
}

closed_vocabulary! {
    /// An input the role's bounded interface delivers.
    pub enum RoleInput, "role input" {
        /// The exact signed input of the attempt.
        SignedInput => "signed_input",
        /// The retained terminal result of a role in `depends_on`.
        PredecessorResult => "predecessor_result",
    }
}

closed_vocabulary! {
    /// Evidence an assignee owes before its phase can be resolved.
    pub enum EvidenceObligation, "evidence obligation" {
        /// The actual worker's entry acknowledgement on its assignment.
        EntryAcknowledgement => "entry_acknowledgement",
        /// The worker's retained terminal result.
        TerminalResult => "terminal_result",
    }
}

closed_vocabulary! {
    /// What happens when an assignee's outcome is unknown.
    pub enum IndeterminateDisposition, "indeterminate disposition" {
        /// The attempt stays indeterminate until the canonical reconciliation
        /// rule permits a disposition. Nothing is redispatched meanwhile.
        HoldForReconciliation => "hold_for_reconciliation",
    }
}

/// The most authority an assignment of this role may ever receive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GrantCeiling {
    /// Exact capability tokens from the grant vocabulary Coven signs, such as
    /// `analysis.read`. Psyche compares them byte for byte and never expands
    /// a pattern. Strictly ascending.
    pub capabilities: Vec<String>,
    /// The external scope the capabilities may cover.
    pub scope: ScopePolicy,
}

/// How many assignees one execution gives the role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Cardinality {
    /// At least one.
    pub min: u8,
    /// At most [`MAX_CARDINALITY`], and never below `min`.
    pub max: u8,
}

/// One orchestration role definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RoleDefinition {
    /// Exactly [`SCHEMA_VERSION`].
    pub schema_version: String,
    /// Lowercase words joined by single underscores, at most [`MAX_KEY_BYTES`].
    pub key: String,
    /// Starts at 1. A changed definition is a new version, never an edit.
    pub version: u32,
    /// Human description. It carries no rule.
    pub purpose: String,
    /// Upper bound on any assignment's grant.
    pub grant_ceiling: GrantCeiling,
    /// Runtime behaviors an assignee's runtime must declare. Strictly ascending.
    pub required_runtime_behaviors: Vec<RuntimeBehavior>,
    /// Inputs the bounded interface delivers. Non-empty and strictly ascending.
    pub inputs: Vec<RoleInput>,
    /// Evidence owed. Strictly ascending and always includes `terminal_result`.
    pub evidence_obligations: Vec<EvidenceObligation>,
    /// Roles whose terminal evidence must be verified before this role is
    /// admitted. Strictly ascending keys, never this role's own key.
    pub depends_on: Vec<String>,
    /// Roles whose assignee in the same execution must be a different
    /// enrollment. Strictly ascending keys, never this role's own key.
    pub separated_from: Vec<String>,
    /// Assignees per execution.
    pub cardinality: Cardinality,
    /// Disposition of an unknown outcome.
    pub indeterminate_disposition: IndeterminateDisposition,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GrantCeilingWire {
    capabilities: Vec<String>,
    scope: ScopePolicy,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CardinalityWire {
    min: u8,
    max: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleDefinitionWire {
    schema_version: String,
    key: String,
    version: u32,
    purpose: String,
    #[serde(deserialize_with = "deserialize_object")]
    grant_ceiling: GrantCeilingWire,
    required_runtime_behaviors: Vec<RuntimeBehavior>,
    inputs: Vec<RoleInput>,
    evidence_obligations: Vec<EvidenceObligation>,
    depends_on: Vec<String>,
    separated_from: Vec<String>,
    #[serde(deserialize_with = "deserialize_object")]
    cardinality: CardinalityWire,
    indeterminate_disposition: IndeterminateDisposition,
}

impl From<RoleDefinitionWire> for RoleDefinition {
    fn from(wire: RoleDefinitionWire) -> Self {
        Self {
            schema_version: wire.schema_version,
            key: wire.key,
            version: wire.version,
            purpose: wire.purpose,
            grant_ceiling: GrantCeiling {
                capabilities: wire.grant_ceiling.capabilities,
                scope: wire.grant_ceiling.scope,
            },
            required_runtime_behaviors: wire.required_runtime_behaviors,
            inputs: wire.inputs,
            evidence_obligations: wire.evidence_obligations,
            depends_on: wire.depends_on,
            separated_from: wire.separated_from,
            cardinality: Cardinality {
                min: wire.cardinality.min,
                max: wire.cardinality.max,
            },
            indeterminate_disposition: wire.indeterminate_disposition,
        }
    }
}

impl RoleDefinition {
    /// Decodes and validates one definition from any strict JSON spelling.
    ///
    /// A version other than [`SCHEMA_VERSION`] is refused before any other
    /// rule, so a future version is never misreported as malformed v1.
    pub fn decode(bytes: &[u8]) -> Result<Self, RoleError> {
        if bytes.len() > MAX_DOCUMENT_BYTES {
            return Err(RoleError::TooLarge);
        }
        let value = strict_json(bytes).map_err(|_| RoleError::Shape)?;
        if let Some(version) = value.get("schema_version").and_then(|v| v.as_str())
            && version != SCHEMA_VERSION
        {
            return Err(RoleError::UnsupportedVersion);
        }
        let wire: RoleDefinitionWire = deserialize_object(value).map_err(|_| RoleError::Shape)?;
        let role = Self::from(wire);
        role.validate()?;
        Ok(role)
    }

    /// Decodes a pinned definition, which must be exactly its canonical bytes.
    pub fn decode_canonical(bytes: &[u8]) -> Result<Self, RoleError> {
        let role = Self::decode(bytes)?;
        if role.canonical_bytes()? != bytes {
            return Err(RoleError::NonCanonical);
        }
        Ok(role)
    }

    /// The RFC 8785 bytes of a valid definition.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, RoleError> {
        self.validate()?;
        crate::digest::canonical_bytes(self).map_err(|_| RoleError::Canonicalization)
    }

    /// The pin: SHA-256 over [`Self::canonical_bytes`].
    pub fn digest(&self) -> Result<Sha256Digest, RoleError> {
        self.validate()?;
        crate::digest::digest(self).map_err(|_| RoleError::Canonicalization)
    }

    /// Checks every v1 rule. Construction does not imply validity.
    pub fn validate(&self) -> Result<(), RoleError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(RoleError::UnsupportedVersion);
        }
        require(is_role_key(&self.key), "key")?;
        require(self.version >= 1, "version")?;
        require(
            !self.purpose.is_empty()
                && self.purpose.len() <= MAX_PURPOSE_BYTES
                && !self.purpose.chars().any(char::is_control),
            "purpose",
        )?;

        let capabilities = &self.grant_ceiling.capabilities;
        require(
            capabilities.len() <= MAX_CAPABILITIES
                && capabilities.iter().all(|c| is_capability(c))
                && strictly_ascending(capabilities.iter().map(String::as_str)),
            "grant_ceiling.capabilities",
        )?;
        require(
            self.grant_ceiling.scope == ScopePolicy::None || !capabilities.is_empty(),
            "grant_ceiling.scope",
        )?;

        require(
            strictly_ascending(self.required_runtime_behaviors.iter().map(|b| b.as_str())),
            "required_runtime_behaviors",
        )?;
        require(
            !self.inputs.is_empty()
                && strictly_ascending(self.inputs.iter().map(|i| i.as_str()))
                && (!self.inputs.contains(&RoleInput::PredecessorResult)
                    || !self.depends_on.is_empty()),
            "inputs",
        )?;
        require(
            strictly_ascending(self.evidence_obligations.iter().map(|e| e.as_str()))
                && self
                    .evidence_obligations
                    .contains(&EvidenceObligation::TerminalResult),
            "evidence_obligations",
        )?;
        require(self.role_references(&self.depends_on), "depends_on")?;
        require(self.role_references(&self.separated_from), "separated_from")?;
        require(
            self.cardinality.min >= 1
                && self.cardinality.min <= self.cardinality.max
                && self.cardinality.max <= MAX_CARDINALITY,
            "cardinality",
        )?;
        Ok(())
    }

    fn role_references(&self, keys: &[String]) -> bool {
        keys.len() <= MAX_ROLE_REFERENCES
            && keys.iter().all(|k| is_role_key(k) && *k != self.key)
            && strictly_ascending(keys.iter().map(String::as_str))
    }
}

fn require(condition: bool, field: &'static str) -> Result<(), RoleError> {
    if condition {
        Ok(())
    } else {
        Err(RoleError::Invalid { field })
    }
}

fn strictly_ascending<'a>(mut items: impl Iterator<Item = &'a str>) -> bool {
    let Some(mut previous) = items.next() else {
        return true;
    };
    for item in items {
        if item <= previous {
            return false;
        }
        previous = item;
    }
    true
}

/// Lowercase ASCII words of letters and digits joined by single underscores,
/// starting with a letter.
fn is_word_run(value: &str) -> bool {
    value.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && value.split('_').all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

fn is_role_key(value: &str) -> bool {
    value.len() <= MAX_KEY_BYTES && is_word_run(value)
}

/// At least two dot-separated word runs, such as `analysis.read`.
fn is_capability(value: &str) -> bool {
    value.len() <= MAX_CAPABILITY_BYTES
        && value.split('.').count() >= 2
        && value.split('.').all(is_word_run)
}
