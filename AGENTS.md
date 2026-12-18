# EX Agent development workflow

## Phase 1: frozen learning series
- Preserve lessons/m01 through lessons/m10 as standalone, runnable Rust learning projects.
- Do not refactor historical lessons to implement production engine features. Any necessary lesson corrections should be explicit and documented.
- Distinguish fixture demonstrations, compilation/test results and actual model requests. Never claim live API success unless verified.

## Phase 2: general-purpose engine
- Follow docs/ARCHITECTURE.md and docs/ENGINE_ROADMAP.md. Start with the next authorized milestone; update status only after actual implementation and acceptance evidence.
- Implement in Rust using raw model HTTP and a self-owned runtime. No existing agent framework or model SDK. Use standard ecosystem libraries as appropriate.
- Keep core independent of concrete vendor wire formats, HTTP credentials, CLI output, and execution environment. Use ports and adapters, typed events, and capability checks. Preserve provider-scoped replay data.
- Begin with a small workspace and working mock. Add modules/crates only when a stage requires them.
- Validate tools independently of model behavior. Enforce permissions and workspace/sandbox boundaries before enabling side effects. Never blindly retry an unknown side effect.
- Never commit API keys, authorization headers, or private trace data. Use separate explicitly authorized live API checks.
- Preserve meaningful acceptance tests and concise Chinese development/learning notes. Avoid repetitive low-value testing and premature abstractions.
- Changes to architecture, security boundaries, protocol and milestones must be recorded with rationale and limitations.
