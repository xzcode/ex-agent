# Learning workflow

- Use Rust and raw HTTP, not a model SDK or agent framework.
- Implement one lesson at a time. Preserve each previous lesson as a standalone Cargo project under lessons/.
- Keep code short, readable and accompanied by Chinese teaching notes.
- Do not advance to the next lesson without the learner's confirmation.
- Defer general-purpose agent engine architecture until M10 has been completed.
- Never commit or print API keys or Authorization headers.
- Distinguish fixture demonstrations, compilation/test results and actual model requests. Never claim a live request succeeded unless verified.
