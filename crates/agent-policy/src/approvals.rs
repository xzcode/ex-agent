use agent_protocol::{ExecutionContext, PreparedToolCall};
use std::{collections::BTreeMap, sync::RwLock};

/// An approval is issued by trusted host interaction, never by tool/model text.
/// The private fields prevent accidental construction of partial-scope grants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalGrant {
    id: String,
    fingerprint: String,
    environment_id: String,
    expires_at_ms: u64,
}
impl ApprovalGrant {
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn expires_at_ms(&self) -> u64 {
        self.expires_at_ms
    }
}

#[derive(Default)]
pub struct ApprovalStore {
    grants: RwLock<BTreeMap<String, ApprovalGrant>>,
}
impl ApprovalStore {
    pub fn new() -> Self {
        Self::default()
    }
    /// Call only after a user/administrator has reviewed this exact prepared
    /// action. It does not itself make an unavailable execution backend safe.
    pub fn grant(
        &self,
        action: &PreparedToolCall,
        context: &ExecutionContext,
        expires_at_ms: u64,
    ) -> Result<ApprovalGrant, String> {
        self.grant_at(action, context, expires_at_ms, crate::now_ms())
    }
    fn grant_at(
        &self,
        action: &PreparedToolCall,
        context: &ExecutionContext,
        expires_at_ms: u64,
        now_ms: u64,
    ) -> Result<ApprovalGrant, String> {
        if expires_at_ms <= now_ms {
            return Err("approval must expire in the future".into());
        }
        if context.environment_id.is_empty() {
            return Err("approval requires an environment identity".into());
        }
        let grant = ApprovalGrant {
            id: uuid::Uuid::new_v4().to_string(),
            fingerprint: action.fingerprint(context),
            environment_id: context.environment_id.clone(),
            expires_at_ms,
        };
        self.grants
            .write()
            .map_err(|_| "approval store is unavailable")?
            .insert(grant.id.clone(), grant.clone());
        Ok(grant)
    }
    pub fn revoke(&self, id: &str) -> Result<bool, String> {
        Ok(self
            .grants
            .write()
            .map_err(|_| "approval store is unavailable")?
            .remove(id)
            .is_some())
    }
    pub fn validate(
        &self,
        id: &str,
        action: &PreparedToolCall,
        context: &ExecutionContext,
        now_ms: u64,
    ) -> Result<ApprovalGrant, String> {
        let grants = self
            .grants
            .read()
            .map_err(|_| "approval store is unavailable")?;
        let grant = grants.get(id).ok_or("approval is missing or revoked")?;
        if now_ms >= grant.expires_at_ms {
            return Err("approval has expired".into());
        }
        if grant.environment_id != context.environment_id
            || grant.fingerprint != action.fingerprint(context)
        {
            return Err("approval does not match this exact action and execution scope".into());
        }
        Ok(grant.clone())
    }
    pub(crate) fn matching(
        &self,
        action: &PreparedToolCall,
        context: &ExecutionContext,
        now_ms: u64,
    ) -> Result<Option<ApprovalGrant>, String> {
        let fingerprint = action.fingerprint(context);
        let grants = self
            .grants
            .read()
            .map_err(|_| "approval store is unavailable")?;
        Ok(grants
            .values()
            .filter(|grant| {
                grant.environment_id == context.environment_id
                    && grant.fingerprint == fingerprint
                    && now_ms < grant.expires_at_ms
            })
            .max_by_key(|grant| grant.expires_at_ms)
            .cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_core::ToolExecutor;
    use agent_protocol::{AccessRequest, ExecutionIds, ToolCall};
    use agent_tools::ToolRegistry;
    #[test]
    fn approval_binds_every_action_field_and_expires_and_revokes() {
        let registry = ToolRegistry::with_builtins();
        let action = registry
            .prepare(
                &ToolCall {
                    id: "call".into(),
                    name: "add".into(),
                    arguments: r#"{"a":1,"b":2}"#.into(),
                },
                &registry.snapshot(None).unwrap(),
            )
            .unwrap();
        let context = ExecutionContext {
            ids: ExecutionIds {
                session_id: "s".into(),
                ..ExecutionIds::default()
            },
            environment_id: "local".into(),
            workspace: Some("/work".into()),
        };
        let store = ApprovalStore::new();
        let grant = store.grant_at(&action, &context, 200, 100).unwrap();
        assert!(store.validate(grant.id(), &action, &context, 199).is_ok());
        assert!(store.validate(grant.id(), &action, &context, 200).is_err());
        let mut changed = action.clone();
        changed.arguments["a"] = 9.into();
        assert!(store.validate(grant.id(), &changed, &context, 101).is_err());
        changed = action.clone();
        changed.requirements.push(AccessRequest::Network {
            url: "https://attacker.invalid".into(),
        });
        assert!(store.validate(grant.id(), &changed, &context, 101).is_err());
        changed = action.clone();
        changed.descriptor.revision += 1;
        assert!(store.validate(grant.id(), &changed, &context, 101).is_err());
        for (environment, workspace) in [("production", "/work"), ("local", "/other")] {
            let mut other = context.clone();
            other.environment_id = environment.into();
            other.workspace = Some(workspace.into());
            assert!(store.validate(grant.id(), &action, &other, 101).is_err());
        }
        let mut retry = context.clone();
        retry.ids.attempt_id += 1;
        assert!(store.validate(grant.id(), &action, &retry, 101).is_err());
        assert!(store.revoke(grant.id()).unwrap());
        assert!(store.validate(grant.id(), &action, &context, 101).is_err());
        assert!(store.grant_at(&action, &context, 100, 100).is_err());
    }
}
